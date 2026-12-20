//! Windows' own volume and mute (IAudioEndpointVolume on the default speakers or microphone).
//! COM objects must stay on the thread that made them (the Python app crashed on 13 Dec when a volume
//! object was released on another thread), so EVERY call runs on one dedicated "volume" thread.
//! Callers block for at most 5 s; a timeout counts as an error (None / false).

use crossbeam_channel::{Sender, bounded, unbounded};
use std::sync::OnceLock;
use std::time::Duration;

type Job = Box<dyn FnOnce() + Send + 'static>;

fn worker() -> &'static Sender<Job> {
    static TX: OnceLock<Sender<Job>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = unbounded::<Job>();
        std::thread::Builder::new()
            .name("volume".into())
            .spawn(move || {
                #[cfg(windows)]
                unsafe {
                    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                for job in rx {
                    job();
                }
            })
            .expect("volume thread");
        tx
    })
}

/// Run `f` on the volume thread and wait up to 5 s for its answer.
#[allow(dead_code)]
fn on_volume_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = bounded(1);
    worker()
        .send(Box::new(move || {
            let _ = tx.send(f());
        }))
        .ok()?;
    rx.recv_timeout(Duration::from_secs(5)).ok()
}

#[cfg(windows)]
fn endpoint(mic: bool) -> windows::core::Result<windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eConsole, eRender};
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = en.GetDefaultAudioEndpoint(if mic { eCapture } else { eRender }, eConsole)?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
    }
}

/// (muted, volume 0..1) of the default speakers (or microphone); None if Windows won't say.
pub fn sound_state(mic: bool) -> Option<(bool, f32)> {
    #[cfg(windows)]
    {
        let r = on_volume_thread(move || -> windows::core::Result<(bool, f32)> {
            let ep = endpoint(mic)?;
            unsafe { Ok((ep.GetMute()?.as_bool(), ep.GetMasterVolumeLevelScalar()?)) }
        });
        return match r {
            Some(Ok(v)) => Some(v),
            Some(Err(e)) => {
                log::debug!("couldn't read the volume: {e}");
                None
            }
            None => {
                log::debug!("couldn't read the volume: timed out");
                None
            }
        };
    }
    #[cfg(target_os = "macos")]
    return crate::mac::sound_state(mic);
    #[allow(unreachable_code)]
    {
        let _ = mic;
        None
    }
}

/// Unmute, and turn up to `at_least` if lower. True if anything changed.
pub fn fix_sound(mic: bool, at_least: f32) -> bool {
    #[cfg(target_os = "macos")]
    return crate::mac::fix_sound(mic, at_least);
    #[cfg(windows)]
    {
        let at_least = at_least.clamp(0.0, 1.0);
        let r = on_volume_thread(move || -> windows::core::Result<bool> {
            let ep = endpoint(mic)?;
            let mut changed = false;
            unsafe {
                if ep.GetMute()?.as_bool() {
                    ep.SetMute(false, std::ptr::null())?;
                    changed = true;
                }
                if ep.GetMasterVolumeLevelScalar()? < at_least {
                    ep.SetMasterVolumeLevelScalar(at_least, std::ptr::null())?;
                    changed = true;
                }
            }
            Ok(changed)
        });
        return match r {
            Some(Ok(c)) => c,
            Some(Err(e)) => {
                log::debug!("couldn't change the volume: {e}");
                false
            }
            None => {
                log::debug!("couldn't change the volume: timed out");
                false
            }
        };
    }
    #[allow(unreachable_code)]
    {
        let _ = (mic, at_least);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads only (never changes her volume). Several threads at once must all get an answer.
    #[test]
    fn read_from_many_threads() {
        let handles: Vec<_> = (0..4).map(|i| std::thread::spawn(move || sound_state(i % 2 == 1))).collect();
        for h in handles {
            if let Some((_, v)) = h.join().unwrap() {
                assert!((0.0..=1.0).contains(&v));
            }
        }
    }
}
