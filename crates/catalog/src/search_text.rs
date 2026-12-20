use pinyin::ToPinyin;

const MAX_FOLDED_CHARS: usize = 96;
const SHORT_LATIN_TERM_CHARS: usize = 2;
const MAX_SHORT_WORD_CHARS: usize = 32;
/// 未打完的拼音音节至少要有这么长才允许单独命中，
/// 否则 `pi` 之类的短片段会命中「视频」的 `pin`。
const MIN_PARTIAL_SYLLABLE_CHARS: usize = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchText {
    full: String,
    initials: String,
    word_initials: String,
    pinyin_full: String,
    pinyin_initials: String,
    syllables: Vec<String>,
    pinyin_syllables: Vec<String>,
    latin_words: Vec<String>,
    short_word_initials: String,
}

impl SearchText {
    pub fn from_text(text: &str) -> Self {
        let (latin_words, short_word_initials) = extract_latin_words(text);
        let mut full = String::new();
        let mut initials = String::new();
        let mut word_initials = String::new();
        let mut pinyin_full = String::new();
        let mut pinyin_initials = String::new();
        let mut syllables = Vec::new();
        let mut pinyin_syllables = Vec::new();
        let mut word_start = true;
        let mut previous_was_lowercase = false;
        for character in text.chars().take(MAX_FOLDED_CHARS) {
            if let Some(pinyin) = character.to_pinyin() {
                let plain = pinyin.plain();
                full.push_str(plain);
                syllables.push(plain.to_owned());
                pinyin_full.push_str(plain);
                pinyin_syllables.push(plain.to_owned());
                if let Some(first) = plain.chars().next() {
                    initials.push(first);
                    pinyin_initials.push(first);
                    word_initials.push(first);
                }
                word_start = true;
                previous_was_lowercase = false;
            } else {
                let lower = character.to_lowercase().next().unwrap_or(character);
                full.push(lower);
                syllables.push(lower.to_string());
                initials.push(lower);
                if character.is_alphabetic()
                    && (word_start || (character.is_uppercase() && previous_was_lowercase))
                {
                    word_initials.push(lower);
                }
                word_start = !character.is_alphanumeric() && character != '.';
                previous_was_lowercase = character.is_lowercase();
            }
        }
        Self {
            full,
            initials,
            word_initials,
            pinyin_full,
            pinyin_initials,
            syllables,
            pinyin_syllables,
            latin_words,
            short_word_initials,
        }
    }

    pub fn full(&self) -> &str {
        &self.full
    }

    pub fn initials(&self) -> &str {
        &self.initials
    }

    pub fn word_initials(&self) -> &str {
        &self.word_initials
    }

    pub fn pinyin_full(&self) -> &str {
        &self.pinyin_full
    }

    pub fn pinyin_initials(&self) -> &str {
        &self.pinyin_initials
    }

    pub fn has_pinyin(&self) -> bool {
        !self.pinyin_syllables.is_empty()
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
        Self::syllable_run_in(&self.syllables, term, anchored)
    }

    pub fn pinyin_starts_with(&self, term: &str) -> bool {
        Self::syllable_run_in(&self.pinyin_syllables, term, true)
    }

    pub fn pinyin_contains(&self, term: &str) -> bool {
        Self::syllable_run_in(&self.pinyin_syllables, term, false)
    }

    fn syllable_run_in(syllables: &[String], term: &str, anchored: bool) -> bool {
        if term.is_empty() || syllables.is_empty() {
            return false;
        }
        let last_start = if anchored { 0 } else { syllables.len() - 1 };
        for start in 0..=last_start {
            let mut rest = term;
            let mut full_matched = 0usize;
            for syllable in &syllables[start..] {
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
        self.match_score(term).is_some()
    }

    /// Returns a relative quality score for a single query term.
    ///
    /// Short Latin terms only match a natural word at its prefix/suffix or
    /// through word initials. This keeps `pi` useful for `Pipit` and
    /// `profile_info`, while preventing arbitrary hits inside identifiers such
    /// as `mapping` or encoded blobs.
    pub fn match_score(&self, term: &str) -> Option<i32> {
        let term = term.to_lowercase();
        let term = term.as_str();
        if term.is_empty() {
            return None;
        }
        if is_short_latin_term(term) {
            return self.short_latin_match_score(term);
        }

        let mut best: Option<i32> = None;
        let mut consider = |score: i32| {
            best = Some(best.map_or(score, |current| current.max(score)));
        };

        if self.full == term {
            consider(108);
        }
        if self.full_starts_with(term) {
            consider(if self.full.starts_with(term) { 94 } else { 84 });
        }
        if self.full_contains(term) {
            consider(72);
        }
        if self.pinyin_initials == term {
            consider(100);
        } else if self.pinyin_initials.starts_with(term) {
            consider(86);
        } else if self.pinyin_initials.contains(term) {
            consider(70);
        }
        if self.word_initials == term {
            consider(100);
        } else if self.word_initials.starts_with(term) {
            consider(88);
        } else if self.word_initials.contains(term) {
            consider(70);
        }
        if self.initials == term {
            consider(92);
        } else if self.initials.starts_with(term) {
            consider(82);
        } else if self.initials.contains(term) {
            consider(66);
        }
        best
    }

    fn short_latin_match_score(&self, term: &str) -> Option<i32> {
        let mut best: Option<i32> = None;
        let mut consider = |score: i32| {
            best = Some(best.map_or(score, |current| current.max(score)));
        };

        if self.pinyin_initials == term {
            consider(96);
        } else if self.pinyin_initials.starts_with(term) {
            consider(86);
        } else if self.pinyin_initials.contains(term) {
            consider(72);
        }

        if self.short_word_initials == term {
            consider(94);
        } else if self.short_word_initials.starts_with(term) {
            consider(84);
        } else if self.short_word_initials.contains(term) {
            consider(70);
        }

        for word in &self.latin_words {
            if word.len() > MAX_SHORT_WORD_CHARS {
                continue;
            }
            if short_latin_word_matches(word, term, ShortLatinMatchMode::Edge) {
                if word == term {
                    consider(104);
                } else if word.starts_with(term) {
                    consider(90);
                } else {
                    consider(76);
                }
            }
        }
        best
    }

    pub fn matches_short_latin_word_fragment(&self, term: &str) -> bool {
        let term = term.to_lowercase();
        if !is_short_latin_term(&term) {
            return false;
        }
        self.latin_words
            .iter()
            .filter(|word| word.len() <= MAX_SHORT_WORD_CHARS)
            .any(|word| short_latin_word_matches(word, &term, ShortLatinMatchMode::Edge))
    }
}

pub fn is_short_latin_term(term: &str) -> bool {
    let count = term.chars().count();
    (1..=SHORT_LATIN_TERM_CHARS).contains(&count)
        && term
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
}

pub fn short_latin_word_edge_matches(text: &str, term: &str) -> bool {
    let term = term.to_lowercase();
    if !is_short_latin_term(&term) {
        return text.to_lowercase().contains(&term);
    }
    short_latin_word_matches_in_text(text, &term, ShortLatinMatchMode::Edge)
}

pub fn short_latin_whole_word_matches(text: &str, term: &str) -> bool {
    let term = term.to_lowercase();
    if !is_short_latin_term(&term) {
        return text.to_lowercase().contains(&term);
    }
    short_latin_word_matches_in_text(text, &term, ShortLatinMatchMode::Whole)
}

#[derive(Clone, Copy)]
enum ShortLatinMatchMode {
    Edge,
    Whole,
}

fn short_latin_word_matches(word: &str, term: &str, mode: ShortLatinMatchMode) -> bool {
    match mode {
        ShortLatinMatchMode::Edge => word == term || word.starts_with(term) || word.ends_with(term),
        ShortLatinMatchMode::Whole => word == term,
    }
}

fn short_latin_word_matches_in_text(text: &str, term: &str, mode: ShortLatinMatchMode) -> bool {
    let mut raw_start = None;
    let mut bounded_end = 0usize;
    for (index, character) in text.char_indices().take(MAX_FOLDED_CHARS) {
        bounded_end = index + character.len_utf8();
        if character.is_ascii_alphanumeric() {
            if raw_start.is_none() {
                raw_start = Some(index);
            }
        } else if let Some(start) = raw_start.take()
            && ascii_raw_word_matches(&text[start..index], term, mode)
        {
            return true;
        }
    }
    raw_start.is_some_and(|start| ascii_raw_word_matches(&text[start..bounded_end], term, mode))
}

fn ascii_raw_word_matches(raw_word: &str, term: &str, mode: ShortLatinMatchMode) -> bool {
    if raw_word.is_empty() || raw_word.len() > MAX_SHORT_WORD_CHARS {
        return false;
    }
    let mut piece_start = 0usize;
    let mut previous_was_lowercase = false;
    for (index, character) in raw_word.char_indices() {
        if character.is_ascii_uppercase() && previous_was_lowercase && index > piece_start {
            if ascii_piece_matches(&raw_word[piece_start..index], term, mode) {
                return true;
            }
            piece_start = index;
        }
        previous_was_lowercase = character.is_ascii_lowercase();
    }
    ascii_piece_matches(&raw_word[piece_start..], term, mode)
}

fn ascii_piece_matches(piece: &str, term: &str, mode: ShortLatinMatchMode) -> bool {
    if piece.eq_ignore_ascii_case(term) {
        return true;
    }
    if matches!(mode, ShortLatinMatchMode::Whole) || piece.len() < term.len() {
        return false;
    }
    piece[..term.len()].eq_ignore_ascii_case(term)
        || piece[piece.len() - term.len()..].eq_ignore_ascii_case(term)
}

fn extract_latin_words(text: &str) -> (Vec<String>, String) {
    let mut words = Vec::new();
    let mut initials = String::new();
    let bounded = text.chars().take(MAX_FOLDED_CHARS).collect::<String>();

    let mut raw_word = String::new();
    let mut raw_is_initial = true;
    let mut previous_delimiter = None;
    let flush = |raw_word: &mut String,
                 raw_is_initial: bool,
                 words: &mut Vec<String>,
                 initials: &mut String| {
        if raw_word.is_empty() || raw_word.len() > MAX_SHORT_WORD_CHARS {
            raw_word.clear();
            return;
        }
        let first_word_index = words.len();
        let mut current = String::new();
        let mut previous_was_lowercase = false;
        for character in raw_word.chars() {
            if character.is_ascii_uppercase() && previous_was_lowercase && !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            current.push(character.to_ascii_lowercase());
            previous_was_lowercase = character.is_ascii_lowercase();
        }
        if !current.is_empty() {
            words.push(current);
        }
        if raw_is_initial {
            for word in &words[first_word_index..] {
                if let Some(first) = word.chars().next() {
                    initials.push(first);
                }
            }
        }
        raw_word.clear();
    };

    for character in bounded.chars() {
        if character.is_ascii_alphanumeric() {
            if raw_word.is_empty() {
                raw_is_initial = previous_delimiter != Some('.');
            }
            raw_word.push(character);
        } else {
            flush(&mut raw_word, raw_is_initial, &mut words, &mut initials);
            previous_delimiter = Some(character);
        }
    }
    flush(&mut raw_word, raw_is_initial, &mut words, &mut initials);
    (words, initials)
}

#[cfg(test)]
mod tests {
    use super::{SearchText, short_latin_whole_word_matches, short_latin_word_edge_matches};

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
    fn short_latin_terms_use_word_edges_or_initials_instead_of_interior_noise() {
        let mapping = SearchText::from_text("mapping");
        assert!(
            !mapping.matches_term("pi"),
            "`pi` is inside `mapping` but is neither an edge nor an initial"
        );

        let package = SearchText::from_text("package.json");
        assert!(!package.matches_term("pi"));
        assert!(!package.matches_term("pj"));
        assert!(package.matches_term("ge"));
        assert!(package.matches_term("js"));

        let clash = SearchText::from_text("Clash Verge");
        for query in ["cl", "ge", "cv"] {
            assert!(clash.matches_term(query), "{query} should match");
        }
        assert!(!clash.matches_term("ch"));

        let encoded = SearchText::from_text("sha512-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789");
        assert!(!encoded.matches_term("pi"));

        assert!(short_latin_word_edge_matches("Pipit rocks", "pi"));
        assert!(short_latin_word_edge_matches("api endpoint", "pi"));
        assert!(!short_latin_word_edge_matches("mapping", "pi"));
        assert!(!short_latin_whole_word_matches("PID 4321", "pi"));
        assert!(short_latin_whole_word_matches("pi worker", "pi"));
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

    #[test]
    fn latin_words_support_contiguous_fragments_and_word_initials() {
        let text = SearchText::from_text("Clash Verge");
        assert_eq!(text.word_initials(), "cv");
        for query in ["cl", "ver", "ge", "cv"] {
            assert!(text.matches_term(query), "{query} should match");
        }
        for query in ["ch", "vc", "lver"] {
            assert!(!text.matches_term(query), "{query} should not match");
        }
    }

    #[test]
    fn camel_case_and_mixed_names_have_bounded_word_initials() {
        assert_eq!(SearchText::from_text("PowerToys").word_initials(), "pt");
        assert_eq!(
            SearchText::from_text("Clash Verge 2026").word_initials(),
            "cv"
        );
        let mixed = SearchText::from_text("Visual Studio 微信");
        assert_eq!(mixed.word_initials(), "vswx");
        assert!(mixed.matches_term("vswx"));
    }
}
