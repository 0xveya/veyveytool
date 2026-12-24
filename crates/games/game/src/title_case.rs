/// "NoDeath" becomes "No Death".
pub fn title_case_from_pascal_case(string: &str) -> String {
    /// Words that read as acronyms: `DisableAi` is "Disable AI".
    const ACRONYMS: &[&str] = &["Ai", "Dlc", "Fp", "Fps", "Hp", "Hud", "Npc", "Rfbs"];
    let mut formatted = String::with_capacity(string.len() + 4);
    let mut word = String::new();
    let flush = |word: &mut String, formatted: &mut String| {
        if word.is_empty() {
            return;
        }
        if !formatted.is_empty() {
            formatted.push(' ');
        }
        if ACRONYMS.contains(&word.as_str()) {
            formatted.push_str(&word.to_ascii_uppercase());
        } else {
            formatted.push_str(word);
        }
        word.clear();
    };
    for ch in string.chars() {
        if ch.is_uppercase() {
            flush(&mut word, &mut formatted);
        }
        word.push(ch);
    }
    flush(&mut word, &mut formatted);
    formatted
}

#[cfg(test)]
mod tests {
    #[test]
    fn title_case_keeps_acronyms() {
        use super::title_case_from_pascal_case as t;
        assert_eq!(t("DisableAi"), "Disable AI");
        assert_eq!(t("FpsCap"), "FPS Cap");
        assert_eq!(t("SetRfbsOnLoad"), "Set RFBS On Load");
        assert_eq!(t("AiRepeatAct"), "AI Repeat Act");
        assert_eq!(t("Aim"), "Aim");
    }
}
