//! Text rules for the voice: wake word, stop words, yes/no, questions, sentence splitting.
//! Patterns are ported byte-for-byte from the Python app (spec audio.md §2.1, §4.1, §4.6, §5, §6.2).
use fancy_regex::Regex as FRegex;
use parking_lot::RwLock;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

/// How the recogniser tends to write "Alo" when it hears it.
pub const NAME: &str = r"(?:alo|aloe|allo|alow|arlo|halo|hallo|a\s?low)";
pub const GREETING: &str = r"(?:hey|hi|hiya|hello|ok|okay|oi|oh)";
/// Mandarin: 阿洛 (Ā luò), and the ways a recogniser writes a name it hasn't seen before.
pub const ZH_NAME: &str = r"(?:阿洛|阿罗|阿羅|阿珞|阿落|啊洛|阿乐|阿樂|艾洛|alo)";
pub const ZH_GREETING: &str = r"(?:嘿|嗨|喂|哈喽|哈囉|你好|您好|hey|hi)";
pub const PUNCT: &str = " ,.!?-，。！？、：:；;…";

static WAKE: LazyLock<FRegex> = LazyLock::new(|| {
    FRegex::new(&format!(
        r"(?i)^\W*(?:(?:um|uh|er|so|right)\W+)?(?:{GREETING}\W+{NAME}|{NAME})(?![\w-])\W*"
    ))
    .unwrap()
});
/// Names allowed WITHOUT a greeting (halo, hallo, alow, a low need one).
static BARE_OK: LazyLock<FRegex> = LazyLock::new(|| {
    FRegex::new(r"(?i)^\W*(?:(?:um|uh|er|so|right)\W+)?(?:alo|aloe|allo|arlo)(?![\w-])").unwrap()
});
static WAKE_ZH: LazyLock<FRegex> = LazyLock::new(|| {
    FRegex::new(&format!(r"(?i)^[\W嗯呃那]*(?:{ZH_GREETING}[\W]*)?{ZH_NAME}(?![a-z])[\W]*")).unwrap()
});
static GREETING_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("(?i){GREETING}")).unwrap());
static CJK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\x{3400}-\x{9FFF}]").unwrap());
static ALIASES: RwLock<Option<FRegex>> = RwLock::new(None);

static STOP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^\W*(?:(?:ok|okay|hey|alo|aloe|allo|arlo|please)\W+)*(?:stop|stop it|stop talking|stop that|",
        r"be quiet|quiet|shush|shh+|enough|that's enough|that is enough)(?:\W+(?:alo|aloe|allo|arlo|please|now))*\W*$"
    ))
    .unwrap()
});
static STOP_ZH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[\W嗯阿洛]*(?:停|停下|停下来|停一下|别说了|不要说了|安静|够了|好了好了)[\W吧啦了阿洛]*$").unwrap()
});
/// "She hasn't finished her sentence": applied (search) to the live partial transcript.
static UNFINISHED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\b(?:and|but|or|so|um+|uh+|er+|the|a|an|to|of|with|my|your|because|then|like|if|when|is|it's|can you|could you|how do i)|然后|那个|就是|还有|嗯|呃|和|跟|把)\W*$").unwrap()
});
static NON_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\W\d_]+").unwrap());
static TOKENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\w']+|[\x{3400}-\x{9FFF}]").unwrap());
static YES_NO_CLEAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\w' ]").unwrap());
static ALIAS_ZH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"^[\W嗯]*(?:{ZH_GREETING})[\W]*([\x{{3400}}-\x{{9FFF}}]{{2}})")).unwrap()
});
static ALIAS_EN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)^\W*{GREETING}\W+([a-z]+(?:\s[a-z]+)?)")).unwrap());

pub fn has_cjk(text: &str) -> bool {
    CJK.is_match(text)
}

fn strip_punct(s: &str) -> String {
    s.trim_matches(|c| PUNCT.contains(c)).to_string()
}

fn fmatch_end(re: &FRegex, text: &str) -> Option<(usize, String)> {
    match re.find(text) {
        Ok(Some(m)) if m.start() == 0 => Some((m.end(), m.as_str().to_string())),
        _ => None,
    }
}

/// Learned spellings of her "Alo" (voice setup). They only count after a greeting.
pub fn set_aliases(aliases: &[String]) {
    let names: Vec<String> = aliases
        .iter()
        .filter(|a| !a.trim().is_empty())
        .map(|a| fancy_regex::escape(a).into_owned())
        .collect();
    let re = if names.is_empty() {
        None
    } else {
        FRegex::new(&format!(
            r"(?i)^[\W嗯]*(?:{GREETING}|{ZH_GREETING})[\W]*(?:{})(?![\w-])[\W]*",
            names.join("|")
        ))
        .ok()
    };
    *ALIASES.write() = re;
}

/// Did she call Alo? Returns (heard, the rest of what she said).
pub fn find_wake(text: &str) -> (bool, String) {
    if text.is_empty() {
        return (false, String::new());
    }
    if let Some((end, said)) = fmatch_end(&WAKE_ZH, text) {
        if has_cjk(&said) || has_cjk(text) {
            return (true, strip_punct(&text[end..]));
        }
    }
    let Some((end, said)) = fmatch_end(&WAKE, text) else {
        let a = ALIASES.read().as_ref().and_then(|re| fmatch_end(re, text));
        return match a {
            Some((end, _)) => (true, strip_punct(&text[end..])),
            None => (false, String::new()),
        };
    };
    if !GREETING_RE.is_match(&said) && fmatch_end(&BARE_OK, &said).is_none() {
        return (false, String::new()); // "Hello there" or "a low price" on the TV
    }
    (true, strip_punct(&text[end..]))
}

static SV_ZH_GREET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([\W嗯呃那]*)黑").unwrap());
static SV_EN_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(\W*)(?:hey|hi|hiya|he|hy|h|hai|hei|heh|haly|hally)(\W+)(?:allow|hallow|hellow|hllow|hlow|helo|hello|hllo|elo|ello|ella|ele|alla|aloo|a lo|alo|aloe|allo|arlo)\b").unwrap()
});
static SV_EN_NAME2: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(\W*)(?:hello|ok|okay|oh)(\W+)(?:allow|hallow|hellow|hllow|hlow|helo|hllo|elo|ello|ella|alla|aloo)\b").unwrap()
});
/// A question or request after a non-canonical spelling of the name ("阿乐怎么把字变大").
static ZH_ASK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"怎么|怎样|什么|吗|呢|几|哪|谁|帮|请|能不能|可以|为什么|告诉|打开|关掉|给我|看看|多少").unwrap()
});
static ZH_GREETING_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("(?i){ZH_GREETING}")).unwrap());

/// SenseVoice spells a greeting + "Alo" differently from Whisper ("黑阿洛", "HY ALLOW", "HEY HELO").
/// Map those to the forms the Python patterns know. Only touches the very start, after a greeting.
pub fn normalise_transcript(t: &str) -> String {
    let t = SV_ZH_GREET.replace(t, "${1}嘿");
    let t = SV_EN_NAME.replace(&t, "${1}hey${2}alo");
    SV_EN_NAME2.replace(&t, "${1}hey${2}alo").into_owned()
}

/// find_wake for a SenseVoice transcript: normalised first; Whisper-era spellings of the Mandarin name
/// (阿罗, 阿乐 …) only count after a greeting or before a question/request, because SenseVoice writes 阿洛
/// when it hears the name clearly and those spellings are ordinary names ("阿罗他们家住在楼下" must not wake).
pub fn find_wake_transcript(t: &str) -> (bool, String) {
    let n = normalise_transcript(t);
    let (heard, rest) = find_wake(&n);
    if !heard {
        return quiet_zh_wake(&n);
    }
    if let Some((_, said)) = fmatch_end(&WAKE_ZH, &n) {
        if has_cjk(&said) || has_cjk(&n) {
            let low = said.to_lowercase();
            let canonical = said.contains("阿洛") || said.contains("啊洛") || low.contains("alo");
            if !canonical && !ZH_GREETING_RE.is_match(&said) && !ZH_ASK.is_match(&rest) {
                return (false, String::new());
            }
        }
    }
    (heard, rest)
}

/// How SenseVoice writes a quiet "嘿，阿洛" on a low-level mic (the owner's H6: "诶阿我现在几点了",
/// "嘿阿婆现在几点了"). Only with a greeting AND a question/request after it, so "啊我觉得…" or
/// "阿婆你吃饭了吗" (grandma) never wake.
static QUIET_ZH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[\p{P}\s嗯呃]*(?:嘿|黑|诶|欸|哎|嗨|喂)[\p{P}\s]*阿(?:我|窝|喔|哦|沃|握|卧|婆)[\p{P}\s]*(.*)$").unwrap()
});

fn quiet_zh_wake(n: &str) -> (bool, String) {
    match QUIET_ZH.captures(n) {
        Some(c) if ZH_ASK.is_match(&c[1]) && is_question(&c[1]) => (true, strip_punct(&c[1])),
        _ => (false, String::new()),
    }
}

/// Is this "stop" (and not Alo's own words coming back through the mic)?
pub fn is_stop(text: &str, alo_said: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || !(STOP.is_match(text) || STOP_ZH.is_match(text)) {
        return false;
    }
    let word = NON_WORD.replace_all(text, " ").trim().to_lowercase();
    !alo_said.to_lowercase().contains(&word)
}

pub fn is_question(rest: &str) -> bool {
    let s = strip_punct(rest);
    if has_cjk(&s) {
        CJK.find_iter(&s).count() >= 3
    } else {
        s.split_whitespace().count() >= 2
    }
}

/// Is what she said in `lang` ("zh" or "en")? Chinese speech has Chinese characters; English has none.
pub fn same_language(heard: &str, lang: &str) -> bool {
    has_cjk(heard) == lang.starts_with("zh")
}

/// Is what she said mostly Alo's own words (the mic hearing the speaker)?
pub fn echo_of(heard: &str, alo_said: &str) -> bool {
    let low = heard.to_lowercase();
    let tokens: Vec<&str> = TOKENS.find_iter(&low).map(|m| m.as_str()).collect();
    if tokens.is_empty() {
        return false;
    }
    let said_low = alo_said.to_lowercase();
    let said: HashSet<&str> = TOKENS.find_iter(&said_low).map(|m| m.as_str()).collect();
    let n = tokens.iter().filter(|t| said.contains(*t)).count();
    n as f32 >= 0.6 * tokens.len() as f32
}

const YES_WORDS: &[&str] = &["yes", "yeah", "yep", "ok", "okay", "sure", "please", "go ahead", "do it"];
const NO_WORDS: &[&str] = &["no", "nope", "stop", "don't", "dont", "cancel", "wait"];
/// Chinese "no" words are checked first, because 不 turns a yes into a no (好 / 不好, 要 / 不要).
const ZH_NO: &[&str] = &["不", "别", "没", "停", "取消", "等一下", "等等", "算了"];
const ZH_YES: &[&str] = &["好", "是", "对", "可以", "行", "要", "嗯", "做吧", "来吧", "没问题", "没事"];

pub fn interpret_yes_no(text: &str) -> Option<bool> {
    if text.is_empty() {
        return None;
    }
    if has_cjk(text) {
        if text.contains("没问题") || text.contains("没事") {
            return Some(true);
        }
        if ZH_NO.iter().any(|w| text.contains(w)) {
            return Some(false);
        }
        if ZH_YES.iter().any(|w| text.contains(w)) {
            return Some(true);
        }
    }
    let low = text.to_lowercase();
    let cleaned = YES_NO_CLEAN.replace_all(&low, " ");
    let words: HashSet<&str> = cleaned.split_whitespace().collect();
    if NO_WORDS.iter().any(|w| words.contains(w)) {
        return Some(false);
    }
    if YES_WORDS.iter().any(|w| words.contains(w) || (w.contains(' ') && low.contains(w))) {
        return Some(true);
    }
    None
}

/// The live partial transcript ends with "and", "um", 然后…: give her longer to finish.
pub fn unfinished(partial: &str) -> bool {
    UNFINISHED.is_match(partial)
}

/// Split after `.`/`!`/`?` followed by whitespace, or after `。！？` (optional whitespace).
pub fn split_sentences(text: &str) -> Vec<String> {
    let text = text.trim();
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        cur.push(c);
        let cut = match c {
            '。' | '！' | '？' => true,
            '.' | '!' | '?' => chars.peek().is_some_and(|n| n.is_whitespace()),
            _ => false,
        };
        if cut {
            while chars.peek().is_some_and(|n| n.is_whitespace()) {
                chars.next();
            }
            parts.push(std::mem::take(&mut cur));
        }
    }
    parts.push(cur);
    parts.into_iter().filter(|p| !p.trim().is_empty()).collect()
}

/// Glue transcript pieces: no space between two CJK characters.
pub fn join_segments<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for p in parts {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        let glue = match (out.chars().last(), p.chars().next()) {
            (None, _) => "",
            (Some(a), Some(b)) if has_cjk(&a.to_string()) && has_cjk(&b.to_string()) => "",
            _ => " ",
        };
        out.push_str(glue);
        out.push_str(p);
    }
    out.trim().to_string()
}

const COMMON: &[&str] =
    &["hello", "hi", "hey", "oh", "ok", "okay", "yes", "no", "the", "a", "i", "you", "so", "and", "um", "uh"];

/// How she says Alo when the recogniser writes it as something else ("Hey, a lot." -> "a lot").
pub fn alias_from(text: &str) -> Option<String> {
    let text = text.trim();
    if let Some(c) = ALIAS_ZH.captures(text) {
        return Some(c[1].to_string());
    }
    let m = ALIAS_EN.captures(text)?;
    let low = m[1].to_lowercase();
    let mut words: Vec<&str> = low.split_whitespace().collect();
    if words.len() == 2 && (words[1].chars().count() > 4 || COMMON.contains(&words[1])) {
        words.truncate(1); // "hey alan, what's ..."
    }
    let alias = words.join(" ");
    if COMMON.contains(&alias.as_str()) || alias.chars().count() < 3 { None } else { Some(alias) }
}

/// Learned speech bar from voice and room loudness.
pub fn gate_ratio(voice_rms: f32, room_rms: f32) -> f32 {
    if voice_rms <= 0.0 || room_rms <= 0.0 {
        return 2.5;
    }
    ((voice_rms / room_rms * 0.4).clamp(1.8, 3.5) * 100.0).round() / 100.0
}

/// Only a filler sound ("嗯", "啊", "um", "hmm"), or nothing but punctuation: a cough, a thinking
/// noise or the room, not a question. Not asked of yes/no replies, where 嗯 means yes.
pub fn is_filler(text: &str) -> bool {
    const ZH: &str = "嗯啊阿哦噢喔呃额唉哎诶欸呀嘛哈呵唔恩";
    const EN: &[&str] = &["um", "umm", "uh", "uhh", "uhm", "hm", "hmm", "hmmm", "mm", "mmm", "mhm", "ah", "ahh", "oh", "er", "erm", "eh", "ha", "huh"];
    let mut word = String::new();
    let mut words = Vec::new();
    for c in text.chars() {
        if c.is_alphanumeric() && !ZH.contains(c) {
            word.extend(c.to_lowercase());
        } else if !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words.iter().all(|w| EN.contains(&w.as_str()))
}

/// Recogniser output cleanup: SenseVoice tags like `<|zh|>`, extra spaces.
pub fn clean_transcript(text: &str) -> String {
    static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<\|[^|]*\|>").unwrap());
    TAGS.replace_all(text, "").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_language_tells_tv_from_her() {
        assert!(same_language("今天天气怎么样", "zh"));
        assert!(same_language("打开 Chrome 怎么弄", "zh"));
        assert!(!same_language("AO N HE IS A PERFECT TI AS MISSING", "zh"));
        assert!(same_language("what time is it", "en"));
        assert!(!same_language("现在几点了", "en"));
    }

    #[test]
    fn wake_english() {
        assert_eq!(find_wake("Hey Alo, what time is it?"), (true, "what time is it".into()));
        assert_eq!(find_wake("Alo"), (true, "".into()));
        assert_eq!(find_wake("Um, hello Alo."), (true, "".into()));
        assert_eq!(find_wake("okay arlo how do I zoom"), (true, "how do I zoom".into()));
        assert_eq!(find_wake("Hey a low, help"), (true, "help".into()));
        // halo/hallo alone are ordinary words; a greeting anywhere in the prefix lets them through
        assert!(!find_wake("Halo is a game").0);
        assert!(!find_wake("Hallo").0);
        assert!(find_wake("Oh halo").0);
        assert!(!find_wake("Hello there").0);
        assert!(!find_wake("a low price for a sofa").0);
        assert!(!find_wake("Alone at home").0);
        assert!(!find_wake("alo-vera").0);
        assert!(!find_wake("").0);
    }

    #[test]
    fn wake_mandarin() {
        assert_eq!(find_wake("嘿，阿洛，现在几点了？"), (true, "现在几点了".into()));
        assert_eq!(find_wake("阿洛怎么把字变大"), (true, "怎么把字变大".into()));
        assert_eq!(find_wake("嗯，阿罗。"), (true, "".into()));
        assert_eq!(find_wake("嘿阿洛，帮我打电话给女儿。"), (true, "帮我打电话给女儿".into()));
        assert!(find_wake("hey alo 你好").0); // alo inside ZH_NAME counts when the text has CJK
        assert!(!find_wake("阿姨你好").0);
        assert!(!find_wake("罗老师明天来上课。").0);
    }

    #[test]
    fn wake_aliases() {
        assert!(!find_wake("Hey a lot, what time").0);
        set_aliases(&["a lot".into()]);
        assert_eq!(find_wake("Hey, a lot. What time is it?"), (true, "What time is it".into()));
        assert!(!find_wake("a lot of things").0); // only after a greeting
        set_aliases(&[]);
        assert!(!find_wake("Hey a lot").0);
    }

    #[test]
    fn sensevoice_spellings() {
        assert_eq!(find_wake_transcript("黑阿洛帮我打电话给女儿"), (true, "帮我打电话给女儿".into()));
        assert!(find_wake_transcript("黑阿乐现在几点了").0);
        assert!(find_wake_transcript("HY ALLOW WHAT TIME IS IT").0);
        assert_eq!(find_wake_transcript("HEY HELO HOW DO I MAKE IT BIGGER").1, "HOW DO I MAKE IT BIGGER");
        assert!(!find_wake_transcript("阿罗他们家住在楼下").0);
        assert!(find_wake_transcript("阿洛怎么把字变大").0);
        assert!(!find_wake_transcript("HELLO 今天天气不错").0);
        assert!(!find_wake_transcript("hello how are you").0);
        assert!(find_wake_transcript("HE ELE WHEN TIME IS IT").0);
        assert!(find_wake_transcript("HEY HELLO WHAT TIME IS IT").0);
        assert!(!find_wake_transcript("oh hello there").0);
        assert!(find_wake_transcript("阿乐怎么把字变大").0);
    }

    #[test]
    fn stop_words() {
        assert!(is_stop("Stop.", ""));
        assert!(is_stop("OK stop it please", ""));
        assert!(is_stop("that's enough", ""));
        assert!(is_stop("shhh", ""));
        assert!(is_stop("停下来吧", ""));
        assert!(is_stop("阿洛，别说了", ""));
        assert!(!is_stop("stop the music now and play", ""));
        assert!(!is_stop("Stop.", "Press stop to end the video.")); // Alo's own word
        assert!(!is_stop("", ""));
    }

    #[test]
    fn questions_and_echo() {
        assert!(is_question("what time is it?"));
        assert!(!is_question("hello"));
        assert!(is_question("现在几点"));
        assert!(!is_question("你好"));
        assert!(echo_of("press the blue button", "Now press the blue button at the top."));
        assert!(!echo_of("how do I print", "Now press the blue button at the top."));
        assert!(!echo_of("", "anything"));
    }

    #[test]
    fn yes_no() {
        assert_eq!(interpret_yes_no("Yes please"), Some(true));
        assert_eq!(interpret_yes_no("go ahead."), Some(true));
        assert_eq!(interpret_yes_no("No, don't."), Some(false));
        assert_eq!(interpret_yes_no("Okay but wait"), Some(false));
        assert_eq!(interpret_yes_no("maybe"), None);
        assert_eq!(interpret_yes_no(""), None);
        assert_eq!(interpret_yes_no("好的"), Some(true));
        assert_eq!(interpret_yes_no("不好"), Some(false));
        assert_eq!(interpret_yes_no("不要"), Some(false));
        assert_eq!(interpret_yes_no("没问题"), Some(true));
        assert_eq!(interpret_yes_no("等一下"), Some(false));
        assert_eq!(interpret_yes_no("嗯 yes"), Some(true));
    }

    #[test]
    fn unfinished_rule() {
        assert!(unfinished("how do I make the"));
        assert!(unfinished("I want to, um"));
        assert!(unfinished("我想然后"));
        assert!(unfinished("Can you"));
        assert!(!unfinished("what time is it"));
        assert!(!unfinished("band")); // word boundary
    }

    #[test]
    fn sentences() {
        assert_eq!(split_sentences("Hi there. How are you? Fine!"), vec!["Hi there.", "How are you?", "Fine!"]);
        assert_eq!(split_sentences("你好。我在！好吗？"), vec!["你好。", "我在！", "好吗？"]);
        assert_eq!(split_sentences("Version 1.5 is out."), vec!["Version 1.5 is out."]);
        assert_eq!(split_sentences("  "), Vec::<String>::new());
        assert_eq!(split_sentences("好的。 Then go."), vec!["好的。", "Then go."]);
    }

    #[test]
    fn quiet_h6_spellings() {
        for t in ["诶阿我现在几点了阿我这么法", "嘿阿我现在几点了", "嘿阿婆现在几点了阿婆怎么", "H ELLA WH TIME IS IT H ELLA HOW DO I MAKE THE WRITING BIGGER", "HE ELE WHEN TIME IS IT"] {
            assert!(find_wake_transcript(t).0, "should wake: {t}");
        }
        for t in ["阿婆现在几点了", "阿我觉得不行", "啊我怎么办", "嘿阿姨你在干什么", "诶阿我", "阿婆你吃饭了吗", "嘿阿婆好"] {
            assert!(!find_wake_transcript(t).0, "should stay quiet: {t}");
        }
    }

    #[test]
    fn aliases_and_ratio() {
        assert_eq!(alias_from("Hey, a lot."), Some("a lot".into()));
        assert_eq!(alias_from("hey alan, what's the time"), Some("alan".into()));
        assert_eq!(alias_from("Hey you"), None);
        assert_eq!(alias_from("嘿，阿龙"), Some("阿龙".into()));
        assert_eq!(alias_from("nothing"), None);
        assert_eq!(gate_ratio(0.0, 0.01), 2.5);
        assert_eq!(gate_ratio(0.05, 0.005), 3.5);
        assert_eq!(gate_ratio(0.02, 0.004), 2.0);
        assert_eq!(gate_ratio(0.01, 0.01), 1.8);
    }

    #[test]
    fn joins() {
        assert_eq!(join_segments(["你好", "世界"]), "你好世界");
        assert_eq!(join_segments(["hello", "world"]), "hello world");
        assert_eq!(clean_transcript("<|zh|><|NEUTRAL|>你好"), "你好");
        for f in ["嗯", "嗯。", "啊啊", "呃…", "Um.", "hmm, uh", "", "。", "Oh!"] {
            assert!(is_filler(f), "{f:?}");
        }
        for q in ["嗯，现在几点", "啊，字太小了", "um what time is it", "Ohio", "好", "help", "阿洛"] {
            assert!(!is_filler(q), "{q:?}");
        }
    }
}
