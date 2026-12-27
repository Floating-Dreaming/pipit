use std::borrow::Cow;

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
    /// End byte offsets of each syllable inside `full`.
    syllable_ends: Vec<u32>,
    /// End byte offsets of each pinyin syllable inside `pinyin_full`.
    pinyin_syllable_ends: Vec<u32>,
    /// Concatenated lowercase latin words, split by `latin_word_ends`.
    latin_text: String,
    /// End byte offsets of each latin word inside `latin_text`.
    latin_word_ends: Vec<u32>,
    short_word_initials: String,
}

impl SearchText {
    pub fn from_text(text: &str) -> Self {
        let (latin_text, latin_word_ends, short_word_initials) = extract_latin_words(text);
        let mut full = String::new();
        let mut initials = String::new();
        let mut word_initials = String::new();
        let mut pinyin_full = String::new();
        let mut pinyin_initials = String::new();
        let mut syllable_ends = Vec::new();
        let mut pinyin_syllable_ends = Vec::new();
        let mut word_start = true;
        let mut previous_was_lowercase = false;
        for character in text.chars().take(MAX_FOLDED_CHARS) {
            if let Some(pinyin) = character.to_pinyin() {
                let plain = pinyin.plain();
                full.push_str(plain);
                syllable_ends.push(full.len() as u32);
                pinyin_full.push_str(plain);
                pinyin_syllable_ends.push(pinyin_full.len() as u32);
                if let Some(first) = plain.chars().next() {
                    initials.push(first);
                    pinyin_initials.push(first);
                    word_initials.push(first);
                }
                word_start = true;
                previous_was_lowercase = false;
            } else {
                let lower = fold_char(character);
                full.push(lower);
                syllable_ends.push(full.len() as u32);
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
            syllable_ends,
            pinyin_syllable_ends,
            latin_text,
            latin_word_ends,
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

    /// Initials of Latin words (used by short-Latin matching).
    pub fn short_word_initials(&self) -> &str {
        &self.short_word_initials
    }

    /// Lowercased Latin words concatenated in source order.
    pub fn latin_text(&self) -> &str {
        &self.latin_text
    }

    pub fn has_pinyin(&self) -> bool {
        !self.pinyin_syllable_ends.is_empty()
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
        Self::syllable_run_in(&self.full, &self.syllable_ends, term, anchored)
    }

    pub fn pinyin_starts_with(&self, term: &str) -> bool {
        Self::syllable_run_in(&self.pinyin_full, &self.pinyin_syllable_ends, term, true)
    }

    pub fn pinyin_contains(&self, term: &str) -> bool {
        Self::syllable_run_in(&self.pinyin_full, &self.pinyin_syllable_ends, term, false)
    }

    /// 单次扫描同时判断全拼规则的三种命中方式：100 表示整串精确匹配，
    /// 80 表示从首个音节边界开始匹配，60 表示从其他音节边界开始匹配。
    /// 结果与依次调用 `pinyin_full() == term`、`pinyin_starts_with`、
    /// `pinyin_contains` 一致，但只扫描一次音节边界。
    pub fn pinyin_match_detail(&self, term: &str) -> Option<i32> {
        if term.is_empty() || self.pinyin_syllable_ends.is_empty() {
            return None;
        }
        if self.pinyin_full == term {
            return Some(100);
        }
        for start in 0..self.pinyin_syllable_ends.len() {
            if Self::syllable_run_at(&self.pinyin_full, &self.pinyin_syllable_ends, start, term) {
                return Some(if start == 0 { 80 } else { 60 });
            }
        }
        None
    }

    fn syllable_run_in(text: &str, ends: &[u32], term: &str, anchored: bool) -> bool {
        if term.is_empty() || ends.is_empty() {
            return false;
        }
        let last_start = if anchored { 0 } else { ends.len() - 1 };
        (0..=last_start).any(|start| Self::syllable_run_at(text, ends, start, term))
    }

    fn syllable_run_at(text: &str, ends: &[u32], start: usize, term: &str) -> bool {
        let mut rest = term;
        let mut full_matched = 0usize;
        let mut syllable_start = if start == 0 {
            0
        } else {
            ends[start - 1] as usize
        };
        for end in &ends[start..] {
            let syllable_end = *end as usize;
            let syllable = &text[syllable_start..syllable_end];
            syllable_start = syllable_end;
            if rest == syllable {
                return true;
            }
            if let Some(next) = rest.strip_prefix(syllable) {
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
        false
    }

    pub fn matches_term(&self, term: &str) -> bool {
        let term = lowercase_cow(term);
        self.match_score_lower(&term).is_some()
    }

    /// Like [`SearchText::matches_term`], but `term` must already be lowercase.
    pub fn matches_term_lower(&self, term: &str) -> bool {
        debug_assert_folded(term);
        self.match_score_lower(term).is_some()
    }

    /// Returns a relative quality score for a single query term.
    ///
    /// Short Latin terms only match a natural word at its prefix/suffix or
    /// through word initials. This keeps `pi` useful for `Pipit` and
    /// `profile_info`, while preventing arbitrary hits inside identifiers such
    /// as `mapping` or encoded blobs.
    pub fn match_score(&self, term: &str) -> Option<i32> {
        let term = lowercase_cow(term);
        self.match_score_lower(&term)
    }

    /// Like [`SearchText::match_score`], but `term` must already be lowercase.
    pub fn match_score_lower(&self, term: &str) -> Option<i32> {
        debug_assert_folded(term);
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
        } else if contains_latin_term(&self.pinyin_initials, term) {
            consider(72);
        }

        if self.short_word_initials == term {
            consider(94);
        } else if self.short_word_initials.starts_with(term) {
            consider(84);
        } else if contains_latin_term(&self.short_word_initials, term) {
            consider(70);
        }

        for word in self.latin_words() {
            if word.len() > MAX_SHORT_WORD_CHARS {
                continue;
            }
            if short_latin_word_matches(word, term, ShortLatinMatchMode::Edge) {
                if word == term {
                    return Some(104);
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
        let term = lowercase_cow(term);
        self.matches_short_latin_word_fragment_lower(&term)
    }

    /// Like [`SearchText::matches_short_latin_word_fragment`], but `term` must
    /// already be lowercase.
    pub fn matches_short_latin_word_fragment_lower(&self, term: &str) -> bool {
        debug_assert_folded(term);
        if !is_short_latin_term(term) {
            return false;
        }
        self.latin_words()
            .filter(|word| word.len() <= MAX_SHORT_WORD_CHARS)
            .any(|word| short_latin_word_matches(word, term, ShortLatinMatchMode::Edge))
    }

    /// Boolean form of [`SearchText::matches_term_lower`] for a short-Latin
    /// term. Avoids computing the best match score when only the match/no-match
    /// decision is needed (e.g. the keyword priority rule).
    pub fn matches_short_latin_term_lower(&self, term: &str) -> bool {
        debug_assert_folded(term);
        if !is_short_latin_term(term) {
            return false;
        }
        contains_latin_term(&self.pinyin_initials, term)
            || contains_latin_term(&self.short_word_initials, term)
            || self
                .latin_words()
                .filter(|word| word.len() <= MAX_SHORT_WORD_CHARS)
                .any(|word| short_latin_word_matches(word, term, ShortLatinMatchMode::Edge))
    }

    fn latin_words(&self) -> impl Iterator<Item = &str> + '_ {
        let mut start = 0usize;
        self.latin_word_ends.iter().map(move |end| {
            let end = *end as usize;
            let word = &self.latin_text[start..end];
            start = end;
            word
        })
    }
}

/// Per-character lowercase fold shared by indexed text and query terms. It
/// matches the legacy `char::to_lowercase().next()` folding used by
/// [`SearchText::from_text`], so query `İstanbul` (two-char lowercase expansion
/// in `str::to_lowercase`) still equals the indexed `istanbul`.
fn fold_char(character: char) -> char {
    character.to_lowercase().next().unwrap_or(character)
}

fn lowercase_cow(term: &str) -> Cow<'_, str> {
    if term
        .chars()
        .all(|character| fold_char(character) == character)
    {
        Cow::Borrowed(term)
    } else {
        Cow::Owned(term.chars().map(fold_char).collect())
    }
}

fn debug_assert_folded(term: &str) {
    debug_assert!(
        term.chars()
            .all(|character| fold_char(character) == character),
        "term must already be lowercase/folded: {term:?}"
    );
}

fn fold_text_lowercase(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

pub fn is_short_latin_term(term: &str) -> bool {
    let bytes = term.as_bytes();
    (1..=SHORT_LATIN_TERM_CHARS).contains(&bytes.len())
        && bytes.iter().all(u8::is_ascii_alphanumeric)
}

/// Substring test tuned for 1–2 byte terms (the short-Latin hot path avoids
/// the Two-Way setup cost of `str::contains`). Falls back to `str::contains`
/// for longer terms, so behaviour is identical.
pub fn contains_latin_term(haystack: &str, term: &str) -> bool {
    let needle = term.as_bytes();
    match needle.len() {
        1 => haystack.as_bytes().contains(&needle[0]),
        2 => {
            let (first, second) = (needle[0], needle[1]);
            let bytes = haystack.as_bytes();
            let mut index = 0;
            while index + 1 < bytes.len() {
                if bytes[index] == first && bytes[index + 1] == second {
                    return true;
                }
                index += 1;
            }
            false
        }
        _ => haystack.contains(term),
    }
}

pub fn short_latin_word_edge_matches(text: &str, term: &str) -> bool {
    let term = lowercase_cow(term);
    if !is_short_latin_term(&term) {
        return fold_text_lowercase(text).contains(term.as_ref());
    }
    short_latin_word_matches_in_text(text, &term, ShortLatinMatchMode::Edge)
}

pub fn short_latin_whole_word_matches(text: &str, term: &str) -> bool {
    let term = lowercase_cow(term);
    short_latin_whole_word_matches_lower(text, &term)
}

/// Like [`short_latin_whole_word_matches`], but `term` must already be
/// lowercase.
pub fn short_latin_whole_word_matches_lower(text: &str, term: &str) -> bool {
    debug_assert_folded(term);
    if !is_short_latin_term(term) {
        return fold_text_lowercase(text).contains(term);
    }
    short_latin_word_matches_in_text(text, term, ShortLatinMatchMode::Whole)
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

fn extract_latin_words(text: &str) -> (String, Vec<u32>, String) {
    let mut latin_text = String::new();
    let mut latin_word_ends: Vec<u32> = Vec::new();
    let mut initials = String::new();
    let bounded = text.chars().take(MAX_FOLDED_CHARS).collect::<String>();

    let mut raw_word = String::new();
    let mut raw_is_initial = true;
    let mut previous_delimiter = None;
    let flush = |raw_word: &mut String,
                 raw_is_initial: bool,
                 latin_text: &mut String,
                 latin_word_ends: &mut Vec<u32>,
                 initials: &mut String| {
        if raw_word.is_empty() || raw_word.len() > MAX_SHORT_WORD_CHARS {
            raw_word.clear();
            return;
        }
        let first_word_index = latin_word_ends.len();
        let mut current = String::new();
        let mut previous_was_lowercase = false;
        for character in raw_word.chars() {
            if character.is_ascii_uppercase() && previous_was_lowercase && !current.is_empty() {
                latin_text.push_str(&current);
                latin_word_ends.push(latin_text.len() as u32);
                current.clear();
            }
            current.push(character.to_ascii_lowercase());
            previous_was_lowercase = character.is_ascii_lowercase();
        }
        if !current.is_empty() {
            latin_text.push_str(&current);
            latin_word_ends.push(latin_text.len() as u32);
        }
        if raw_is_initial {
            let mut start = if first_word_index == 0 {
                0
            } else {
                latin_word_ends[first_word_index - 1] as usize
            };
            for end in &latin_word_ends[first_word_index..] {
                let end = *end as usize;
                if let Some(first) = latin_text[start..end].chars().next() {
                    initials.push(first);
                }
                start = end;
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
            flush(
                &mut raw_word,
                raw_is_initial,
                &mut latin_text,
                &mut latin_word_ends,
                &mut initials,
            );
            previous_delimiter = Some(character);
        }
    }
    flush(
        &mut raw_word,
        raw_is_initial,
        &mut latin_text,
        &mut latin_word_ends,
        &mut initials,
    );
    (latin_text, latin_word_ends, initials)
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

    #[test]
    fn pinyin_match_detail_agrees_with_full_starts_with_and_contains() {
        let texts = [
            "",
            "A",
            "微信",
            "视频",
            "图片视频备份",
            "系统设置",
            "Visual Studio 微信",
            "PowerToys 设置",
        ];
        let terms = [
            "",
            "w",
            "we",
            "wei",
            "weix",
            "weixin",
            "weixin2",
            "wx",
            "xin",
            "in",
            "pi",
            "shi",
            "ship",
            "shipin",
            "sp",
            "tupian",
            "tupianshipin",
            "xtsz",
            "vswx",
            "qq",
            "shezhi",
            "视频",
            "SETTINGS",
            "settings",
            "pt",
        ];
        for text in texts {
            let indexed = SearchText::from_text(text);
            for term in terms {
                let expected = if term.is_empty() {
                    None
                } else if indexed.pinyin_full() == term {
                    Some(100)
                } else if indexed.pinyin_starts_with(term) {
                    Some(80)
                } else if indexed.pinyin_contains(term) {
                    Some(60)
                } else {
                    None
                };
                assert_eq!(
                    indexed.pinyin_match_detail(term),
                    expected,
                    "text={text:?} term={term:?} full={:?}",
                    indexed.pinyin_full()
                );
            }
        }
    }

    #[test]
    fn unicode_folding_matches_queries_for_turkish_greek_and_sharp_s() {
        let istanbul = SearchText::from_text("İstanbul");
        assert_eq!(istanbul.full(), "istanbul");
        assert!(istanbul.matches_term("İstanbul"));
        assert!(istanbul.matches_term("istanbul"));
        assert!(istanbul.matches_term("ISTANBUL"));
        assert_eq!(istanbul.match_score("İstanbul"), Some(108));

        let sharp_s = SearchText::from_text("STRAẞE");
        assert_eq!(sharp_s.full(), "straße");
        assert!(sharp_s.matches_term("STRAẞE"));
        assert!(sharp_s.matches_term("Straße"));
        assert!(sharp_s.matches_term("straße"));
        assert!(!sharp_s.matches_term("STRASSE"));

        let greek = SearchText::from_text("ΣΟΦΙΑ");
        assert_eq!(greek.full(), "σοφια");
        assert!(greek.matches_term("ΣΟΦΙΑ"));
        assert!(greek.matches_term("σοφια"));
        assert!(greek.matches_term("Σοφια"));
        assert_eq!(greek.match_score("ΣΟΦΙΑ"), Some(108));

        // Combining marks are kept as distinct characters; no NFC/NFD
        // normalization happens in the hot path.
        let decomposed = SearchText::from_text("cafe\u{307}");
        assert_eq!(decomposed.full(), "cafe\u{307}");
        assert!(decomposed.matches_term("cafe\u{307}"));
        assert!(decomposed.matches_term("CAFE\u{307}"));
        assert!(!decomposed.matches_term("café"));
        let precomposed = SearchText::from_text("café");
        assert!(precomposed.matches_term("café"));
        assert!(!precomposed.matches_term("cafe\u{307}"));

        // Public and `*_lower` entry points agree for folded Unicode terms.
        let samples = [
            "İstanbul",
            "ẞtraße",
            "ΣΟΦΙΑ",
            "cafe\u{307}",
            "café",
            "straße",
        ];
        for text in samples {
            let indexed = SearchText::from_text(text);
            for raw in samples {
                let folded = raw.chars().map(super::fold_char).collect::<String>();
                assert_eq!(
                    indexed.match_score(raw),
                    indexed.match_score_lower(&folded),
                    "text={text:?} term={raw:?}"
                );
                assert_eq!(
                    indexed.matches_term(raw),
                    indexed.matches_term_lower(&folded)
                );
                assert_eq!(
                    indexed.matches_short_latin_word_fragment(raw),
                    indexed.matches_short_latin_word_fragment_lower(&folded)
                );
                assert_eq!(
                    super::short_latin_word_edge_matches(text, raw),
                    super::short_latin_word_edge_matches(text, &folded)
                );
                assert_eq!(
                    super::short_latin_whole_word_matches(text, raw),
                    super::short_latin_whole_word_matches_lower(text, &folded)
                );
            }
        }
    }

    #[test]
    fn contains_latin_term_matches_str_contains_for_two_byte_and_unicode_needles() {
        let haystacks = [
            "",
            "a",
            "ß",
            "straße",
            "STRASSE",
            "é",
            "café",
            "cafe\u{307}",
            "İstanbul",
            "ΣΟΦΙΑ",
            "σοφια",
            "aßéΣ",
            "微信 ß 视频",
        ];
        let needles = [
            "ß", "é", "İ", "Σ", "σ", "ς", "\u{307}", "e\u{307}", "ab", "a", "s", "aa", "İs", "σο",
        ];
        for haystack in haystacks {
            for needle in needles {
                assert_eq!(
                    super::contains_latin_term(haystack, needle),
                    haystack.contains(needle),
                    "haystack={haystack:?} needle={needle:?}"
                );
            }
        }
    }

    #[test]
    fn lowercase_term_helpers_agree_with_public_methods() {
        use super::short_latin_whole_word_matches_lower;

        let texts = [
            "Pipit",
            "微信",
            "Clash Verge",
            "系统设置",
            "package.json",
            "Visual Studio 代码",
            "mapping",
        ];
        let terms = [
            "pi", "s", "wx", "xtsz", "weixin", "shipin", "code", "ta", "PIPIT", "cv",
        ];
        for text in texts {
            let indexed = SearchText::from_text(text);
            for raw in terms {
                let lower = raw.to_lowercase();
                assert_eq!(indexed.match_score(raw), indexed.match_score_lower(&lower));
                assert_eq!(
                    indexed.matches_term(raw),
                    indexed.matches_term_lower(&lower)
                );
                assert_eq!(
                    indexed.matches_short_latin_word_fragment(raw),
                    indexed.matches_short_latin_word_fragment_lower(&lower)
                );
                assert_eq!(
                    super::short_latin_whole_word_matches(text, raw),
                    short_latin_whole_word_matches_lower(text, &lower)
                );
                assert_eq!(super::contains_latin_term(text, raw), text.contains(raw));
                if super::is_short_latin_term(&lower) {
                    assert_eq!(
                        indexed.matches_term_lower(&lower),
                        indexed.matches_short_latin_term_lower(&lower)
                    );
                }
            }
        }
    }
}
