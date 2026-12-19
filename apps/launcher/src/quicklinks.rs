use std::{
    fs,
    path::{Path, PathBuf},
};

const MAX_LINKS: usize = 100;
const MAX_FILE_BYTES: usize = 128 * 1024;
const MAX_KEYWORD_CHARS: usize = 24;
const MAX_TITLE_CHARS: usize = 80;
const MAX_URL_BYTES: usize = 2_048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickLink {
    pub keyword: String,
    pub title: String,
    pub url_template: String,
}

#[derive(Clone, Debug, Default)]
pub struct QuickLinks {
    entries: Vec<QuickLink>,
    path: Option<PathBuf>,
}

impl QuickLinks {
    pub fn load() -> Self {
        let path = state_path();
        let entries = path
            .as_deref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| parse(&text))
            .unwrap_or_default();
        Self { entries, path }
    }

    #[cfg(test)]
    pub(crate) fn with_entries(entries: Vec<QuickLink>) -> Self {
        Self {
            entries,
            path: None,
        }
    }

    pub fn entries(&self) -> &[QuickLink] {
        &self.entries
    }

    pub fn upsert(&mut self, link: QuickLink) -> Result<(), String> {
        validate_link(&link)?;
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|existing| existing.keyword == link.keyword)
        {
            *existing = link;
        } else {
            if self.entries.len() >= MAX_LINKS {
                return Err(format!("快捷链接最多保存 {MAX_LINKS} 条"));
            }
            self.entries.push(link);
        }
        self.entries
            .sort_by(|left, right| left.keyword.cmp(&right.keyword));
        self.persist()
    }

    pub fn remove(&mut self, keyword: &str) -> Result<bool, String> {
        let before = self.entries.len();
        self.entries.retain(|link| link.keyword != keyword);
        if self.entries.len() == before {
            return Ok(false);
        }
        self.persist()?;
        Ok(true)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn ensure_file_exists(&self) {
        let Some(path) = &self.path else {
            return;
        };
        if path.exists() {
            return;
        }
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let template = "# keyword<TAB>title<TAB>url-template (use {query} as the search placeholder)\ngh\tGitHub\thttps://github.com/search?q={query}\n";
        let _ = fs::write(path, template);
    }

    fn persist(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("无法创建快捷链接目录：{error}"))?;
        }
        let text = serialize(&self.entries);
        let temp = path.with_extension("tmp");
        fs::write(&temp, text).map_err(|error| format!("无法写入快捷链接：{error}"))?;
        if fs::rename(&temp, path).is_err() {
            let _ = fs::remove_file(path);
            fs::rename(&temp, path).map_err(|error| format!("无法保存快捷链接：{error}"))?;
        }
        Ok(())
    }
}

pub fn parse_link_command(query: &str) -> Option<LinkCommand> {
    let trimmed = query.trim();
    let lower = trimmed.to_lowercase();
    if lower == "link" {
        return Some(LinkCommand::List);
    }
    if lower == "link edit" {
        return Some(LinkCommand::Edit);
    }
    let rest = lower
        .strip_prefix("link add ")
        .or_else(|| lower.strip_prefix("link remove "))?;
    let original_rest = trimmed.get(trimmed.len() - rest.len()..)?.trim();
    if lower.starts_with("link remove ") {
        return Some(LinkCommand::Remove(original_rest.to_owned()));
    }
    let mut parts = original_rest.splitn(2, char::is_whitespace);
    let keyword = parts.next()?.trim();
    let url = parts.next()?.trim();
    Some(LinkCommand::Add {
        keyword: keyword.to_owned(),
        title: keyword.to_owned(),
        url_template: url.to_owned(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkCommand {
    List,
    Edit,
    Add {
        keyword: String,
        title: String,
        url_template: String,
    },
    Remove(String),
}

pub fn validate_link(link: &QuickLink) -> Result<(), String> {
    let keyword = link.keyword.as_str();
    if keyword.is_empty() || keyword.chars().count() > MAX_KEYWORD_CHARS {
        return Err("快捷链接关键词长度必须为 1 到 24 个字符".to_owned());
    }
    if !keyword
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err("快捷链接关键词只能包含英文字母、数字、连字符和下划线".to_owned());
    }
    if keyword == "link" {
        return Err("关键词 link 为保留命令".to_owned());
    }
    if link.title.trim().is_empty() || link.title.chars().count() > MAX_TITLE_CHARS {
        return Err("快捷链接标题不能为空且不能超过 80 个字符".to_owned());
    }
    let url = link.url_template.trim();
    if url.len() > MAX_URL_BYTES
        || url.chars().any(char::is_control)
        || !(url.starts_with("http://") || url.starts_with("https://"))
    {
        return Err("快捷链接 URL 必须是以 http:// 或 https:// 开头的有效地址".to_owned());
    }
    Ok(())
}

pub fn expand_template(template: &str, query: &str) -> String {
    if template.contains("{query}") {
        template.replace("{query}", &percent_encode(query))
    } else {
        template.to_owned()
    }
}

fn parse(text: &str) -> Vec<QuickLink> {
    if text.len() > MAX_FILE_BYTES {
        return Vec::new();
    }
    let mut links = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('\t');
        let Some(keyword) = fields.next() else {
            continue;
        };
        let Some(title) = fields.next() else {
            continue;
        };
        let Some(url_template) = fields.next() else {
            continue;
        };
        let link = QuickLink {
            keyword: keyword.trim().to_owned(),
            title: title.trim().to_owned(),
            url_template: url_template.trim().to_owned(),
        };
        if validate_link(&link).is_ok()
            && !links
                .iter()
                .any(|existing: &QuickLink| existing.keyword == link.keyword)
        {
            links.push(link);
            if links.len() >= MAX_LINKS {
                break;
            }
        }
    }
    links
}

fn serialize(links: &[QuickLink]) -> String {
    let mut output = String::from("# keyword\ttitle\turl-template\n");
    for link in links {
        output.push_str(&format!(
            "{}\t{}\t{}\n",
            link.keyword, link.title, link.url_template
        ));
    }
    output
}

fn state_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|base| base.join("Pipit").join("quicklinks.tsv"))
}

fn percent_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(*byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::{
        LinkCommand, QuickLink, expand_template, parse, parse_link_command, validate_link,
    };

    #[test]
    fn parses_comments_invalid_rows_and_deduplicates_keywords() {
        let text = "# comment\ngh\tGitHub\thttps://github.com/search?q={query}\nbad\ttitle\tcmd\ngh\tOther\thttps://example.com/?q={query}\n";
        let links = parse(text);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].title, "GitHub");
    }

    #[test]
    fn validates_keywords_and_urls() {
        assert!(
            validate_link(&QuickLink {
                keyword: "gh2".into(),
                title: "GitHub".into(),
                url_template: "https://github.com/search?q={query}".into(),
            })
            .is_ok()
        );
        assert!(
            validate_link(&QuickLink {
                keyword: "has space".into(),
                title: "x".into(),
                url_template: "https://example.com".into(),
            })
            .is_err()
        );
        assert!(
            validate_link(&QuickLink {
                keyword: "ok".into(),
                title: "x".into(),
                url_template: "file:///etc/passwd".into(),
            })
            .is_err()
        );
    }

    #[test]
    fn parses_add_remove_and_edit_commands() {
        assert_eq!(parse_link_command("link"), Some(LinkCommand::List));
        assert_eq!(parse_link_command("link edit"), Some(LinkCommand::Edit));
        assert_eq!(
            parse_link_command("link add gh https://github.com/search?q={query}"),
            Some(LinkCommand::Add {
                keyword: "gh".into(),
                title: "gh".into(),
                url_template: "https://github.com/search?q={query}".into(),
            })
        );
        assert_eq!(
            parse_link_command("link remove gh"),
            Some(LinkCommand::Remove("gh".into()))
        );
    }

    #[test]
    fn expands_templates_with_percent_encoding() {
        assert_eq!(
            expand_template("https://example.com/?q={query}", "hello world"),
            "https://example.com/?q=hello%20world"
        );
        assert_eq!(
            expand_template("https://example.com/", "ignored"),
            "https://example.com/"
        );
    }
}
