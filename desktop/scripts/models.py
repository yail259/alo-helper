"""Fetch Alo's speech models into desktop/src-tauri/models (same layout the app expects).

    python desktop/scripts/models.py            # skip what is already there
    python desktop/scripts/models.py --force

Needs: python 3.10+, `pip install onnx` (only to copy sherpa's metadata into the fp16 Kokoro model).
"""
import argparse
import shutil
import sys
import tarfile
import tempfile
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1] / "src-tauri" / "models"
GH = "https://github.com/k2-fsa/sherpa-onnx/releases/download"
VAD = f"{GH}/asr-models/silero_vad.onnx"
KWS = f"{GH}/kws-models/sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20.tar.bz2"
ASR = f"{GH}/asr-models/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2025-09-09.tar.bz2"
TTS = f"{GH}/tts-models/kokoro-multi-lang-v1_0.tar.bz2"
FP16 = "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.fp16.onnx"

KWS_FILES = [
    "decoder-epoch-13-avg-2-chunk-16-left-64.onnx",
    "encoder-epoch-13-avg-2-chunk-16-left-64.onnx",
    "joiner-epoch-13-avg-2-chunk-16-left-64.onnx",
    "encoder-epoch-13-avg-2-chunk-16-left-64.int8.onnx",
    "joiner-epoch-13-avg-2-chunk-16-left-64.int8.onnx",
    "tokens.txt",
    "en.phone",
]
TTS_KEEP = [
    "voices.bin", "tokens.txt", "lexicon-us-en.txt", "lexicon-gb-en.txt", "lexicon-zh.txt",
    "date-zh.fst", "number-zh.fst", "phone-zh.fst", "LICENSE", "espeak-ng-data", "dict",
]


def fetch(url: str, to: Path) -> Path:
    print("  get", url.rsplit("/", 1)[-1], flush=True)
    to.parent.mkdir(parents=True, exist_ok=True)
    with urllib.request.urlopen(url, timeout=120) as r, open(to, "wb") as f:
        shutil.copyfileobj(r, f, 1 << 20)
    return to


def unpack(archive: Path, into: Path) -> Path:
    with tarfile.open(archive) as t:
        t.extractall(into, filter="data")
    dirs = [p for p in into.iterdir() if p.is_dir()]
    return dirs[0]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--force", action="store_true")
    a = ap.parse_args()
    ROOT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        if a.force or not (ROOT / "vad/silero_vad.onnx").exists():
            print("vad")
            fetch(VAD, ROOT / "vad/silero_vad.onnx")
        if a.force or not (ROOT / "kws" / KWS_FILES[0]).exists():
            print("wake word")
            d = unpack(fetch(KWS, tmp / "kws.tar.bz2"), tmp / "kws")
            (ROOT / "kws").mkdir(exist_ok=True)
            for f in KWS_FILES:
                shutil.copy2(d / f, ROOT / "kws" / f)
        if a.force or not (ROOT / "asr/model.int8.onnx").exists():
            print("speech to text")
            d = unpack(fetch(ASR, tmp / "asr.tar.bz2"), tmp / "asr")
            (ROOT / "asr").mkdir(exist_ok=True)
            for f in ("model.int8.onnx", "tokens.txt"):
                shutil.copy2(d / f, ROOT / "asr" / f)
        if a.force or not (ROOT / "kokoro/model.onnx").exists():
            print("voice (Kokoro, fp16)")
            import onnx  # noqa: PLC0415

            d = unpack(fetch(TTS, tmp / "tts.tar.bz2"), tmp / "tts")
            out = ROOT / "kokoro"
            if out.exists():
                shutil.rmtree(out)
            out.mkdir()
            for f in TTS_KEEP:
                src = d / f
                if src.is_dir():
                    shutil.copytree(src, out / f)
                elif src.exists():
                    shutil.copy2(src, out / f)
            # half-size model with the same inputs; sherpa needs its metadata (voices, sample rate…)
            half = onnx.load(str(fetch(FP16, tmp / "fp16.onnx")))
            meta = onnx.load(str(d / "model.onnx"), load_external_data=False)
            del half.metadata_props[:]
            for p in meta.metadata_props:
                half.metadata_props.add(key=p.key, value=p.value)
            onnx.save(half, str(out / "model.onnx"))
    # the old int8 model from earlier builds is never used
    for old in ROOT.glob("kokoro/*.int8.onnx"):
        old.unlink()
    print("models ready in", ROOT)
    return 0


if __name__ == "__main__":
    sys.exit(main())
