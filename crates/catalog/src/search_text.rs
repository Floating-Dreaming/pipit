use pinyin::ToPinyin;

const MAX_FOLDED_CHARS: usize = 96;
/// 未打完的拼音音节至少要有这么长才允许单独命中，
/// 否则 `pi` 之类的短片段会命中「视频」的 `pin`。
const MIN_PARTIAL_SYLLABLE_CHARS: usize = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchText {
    full: String,
    initials: String,
    syllables: Vec<String>,
}

impl SearchText {
    pub fn from_text(text: &str) -> Self {
        let mut full = String::new();
        let mut initials = String::new();
        let mut syllables = Vec::new();
        for character in text.chars().take(MAX_FOLDED_CHARS) {
            if let Some(pinyin) = character.to_pinyin() {
                let plain = pinyin.plain();
                full.push_str(plain);
                syllables.push(plain.to_owned());
                if let Some(first) = plain.chars().next() {
                    initials.push(first);
                }
            } else {
                let lower = character.to_lowercase().next().unwrap_or(character);
                full.push(lower);
                syllables.push(lower.to_string());
                initials.push(lower);
            }
        }
        Self {
            full,
            initials,
            syllables,
        }
    }

    pub fn full(&self) -> &str {
        &self.full
    }

    pub fn initials(&self) -> &str {
        &self.initials
    }

    /// 全拼匹配：查询必须从音节边界开始。
    ///
    /// 允许末尾音节只打了一部分（`ship` 命中「视频」、`weix` 命中「微信」），
    /// 但单独一个残缺音节必须足够长，且不允许跨音节边界匹配。
    /// 这样 `shipin` / `shi` / `pin` / `sp` 能命中「视频」，而 `pi`、`ip`、`hin`
    /// 这类落在音节内部或跨边界的片段不会命中，避免拼音噪音。
    pub fn full_contains(&self, term: &str) -> bool {
        self.syllable_run(term, false)
    }

    /// 全拼前缀匹配，同样要求从音节边界开始。
    pub fn full_starts_with(&self, term: &str) -> bool {
        self.syllable_run(term, true)
    }

    fn syllable_run(&self, term: &str, anchored: bool) -> bool {
        if term.is_empty() || self.syllables.is_empty() {
            return false;
        }
        let last_start = if anchored {
            0
        } else {
            self.syllables.len() - 1
        };
        for start in 0..=last_start {
            let mut rest = term;
            let mut full_matched = 0usize;
            for syllable in &self.syllables[start..] {
                if rest == *syllable {
                    return true;
                }
                if let Some(next) = rest.strip_prefix(syllable.as_str()) {
                    rest = next;
                    full_matched += 1;
                    if rest.is_empty() {
                        return true;
                    }
                    continue;
                }
                // 查询在这个音节中途结束：只有前面已经吃掉完整音节，
                // 或者残缺部分本身足够长时才接受。
                if syllable.starts_with(rest)
                    && (full_matched > 0 || rest.chars().count() >= MIN_PARTIAL_SYLLABLE_CHARS)
                {
                    return true;
                }
                break;
            }
        }
        false
    }

    pub fn matches_term(&self, term: &str) -> bool {
        self.full_contains(term) || self.initials.contains(term)
    }
}

#[cfg(test)]
mod tests {
    use super::SearchText;

    #[test]
    fn chinese_text_indexes_full_pinyin_and_initials() {
        let text = SearchText::from_text("微信");
        assert_eq!(text.full(), "weixin");
        assert_eq!(text.initials(), "wx");
        assert!(text.matches_term("weixin"));
        assert!(text.matches_term("wx"));
        assert!(!text.matches_term("qq"));
    }

    #[test]
    fn full_pinyin_requires_whole_syllable_alignment() {
        let text = SearchText::from_text("视频");
        assert_eq!(text.full(), "shipin");
        assert!(text.matches_term("shipin"));
        assert!(text.matches_term("shi"));
        assert!(text.matches_term("pin"));
        assert!(text.matches_term("sp"));
        // 未打完的拼音仍然可用：前面已有完整音节。
        assert!(text.matches_term("ship"));
        assert!(
            !text.matches_term("pi"),
            "`pi` is a short partial of the `pin` syllable and must not match"
        );
        assert!(!text.matches_term("ip"));
        assert!(!text.matches_term("hin"));

        let backup = SearchText::from_text("图片视频备份");
        assert!(backup.matches_term("tupian"));
        assert!(backup.matches_term("shipin"));
        assert!(backup.matches_term("beifen"));
        assert!(backup.matches_term("tupianshipin"));
        assert!(!backup.matches_term("pi"));
        assert!(!backup.matches_term("ip"));
        assert!(!backup.matches_term("an"));
    }

    #[test]
    fn partially_typed_pinyin_still_matches() {
        let text = SearchText::from_text("微信");
        assert!(text.matches_term("wei"));
        assert!(text.matches_term("weix"));
        assert!(text.matches_term("weixin"));
        assert!(text.matches_term("xin"));
        // 只有一个残缺音节且太短：不命中。
        assert!(!text.matches_term("we"));
        assert!(!text.matches_term("weixin2"));
    }

    #[test]
    fn latin_names_still_match_by_substring() {
        let text = SearchText::from_text("Pipit");
        assert!(text.matches_term("pi"));
        assert!(text.matches_term("pipit"));
        assert!(text.matches_term("ipi"));

        let pictures = SearchText::from_text("My Pictures");
        assert!(pictures.matches_term("pi"));
        assert!(pictures.matches_term("pic"));
    }

    #[test]
    fn mixed_names_match_pinyin_runs_and_latin_substrings() {
        let text = SearchText::from_text("无标题视频 2023-11-18T122353");
        assert!(text.matches_term("wubiaoti"));
        assert!(text.matches_term("shipin"));
        assert!(text.matches_term("2023"));
        assert!(text.matches_term("wbtsp"));
        assert!(!text.matches_term("pi"));
        assert!(!text.matches_term("ip"));
    }

    #[test]
    fn mixed_text_folds_ascii_and_chinese_with_bounded_output() {
        let text = SearchText::from_text("Visual Studio 代码");
        assert!(text.full().contains("visual studio daima"));
        assert!(text.initials().starts_with("visual studio "));
        let long = SearchText::from_text(&"长".repeat(500));
        assert!(long.full().chars().count() <= 96 * 6);
    }

    #[test]
    fn scattered_letters_do_not_produce_false_matches() {
        let text = SearchText::from_text("Python 3.14 Online Documentation");
        assert!(!text.matches_term("clip"));
        assert!(!text.matches_term("clp"));
    }
}
