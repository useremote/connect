//! Release notes as the dashboard shows them: headings, lists and paragraphs with inline code.

#[derive(Clone, Debug, PartialEq)]
pub struct Inline {
    pub text: String,
    pub code: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(Vec<Inline>),
    Paragraph(Vec<Inline>),
    List(Vec<Vec<Inline>>),
}

/// Markdown links, images, emphasis and tags reduced to their text.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        // ![alt](url) is dropped; [text](url) keeps its text.
        let image = c[i] == '!' && c.get(i + 1) == Some(&'[');
        if c[i] == '[' || image {
            let start = if image { i + 1 } else { i };
            if let Some(close) = (start + 1..c.len()).find(|&j| c[j] == ']') {
                if c.get(close + 1) == Some(&'(') {
                    if let Some(end) = (close + 2..c.len()).find(|&j| c[j] == ')') {
                        if !image {
                            out.extend(&c[start + 1..close]);
                        }
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        if c[i] == '<' {
            if let Some(end) = (i + 1..c.len()).find(|&j| c[j] == '>') {
                i = end + 1;
                continue;
            }
        }
        out.push(c[i]);
        i += 1;
    }
    // **bold** and __bold__, then *em* and _em_ between non-word characters.
    for m in ["**", "__"] {
        while let Some(a) = out.find(m) {
            let Some(b) = out[a + 2..].find(m) else { break };
            if b == 0 {
                break;
            }
            out = format!("{}{}{}", &out[..a], &out[a + 2..a + 2 + b], &out[a + 4 + b..]);
        }
    }
    let mut res = String::new();
    let ch: Vec<char> = out.chars().collect();
    let mut i = 0;
    let word = |c: char| c.is_alphanumeric() || c == '_';
    while i < ch.len() {
        let c0 = ch[i];
        if (c0 == '*' || c0 == '_') && (i == 0 || !word(ch[i - 1])) && ch.get(i + 1).is_some_and(|c| !c.is_whitespace()) {
            if let Some(end) = (i + 1..ch.len()).find(|&j| (ch[j] == '*' || ch[j] == '_') && !ch[j - 1].is_whitespace() && j > i + 1 && ch.get(j + 1).is_none_or(|c| !word(*c))) {
                res.extend(&ch[i + 1..end]);
                i = end + 1;
                continue;
            }
        }
        res.push(c0);
        i += 1;
    }
    res
}

pub fn inline(source: &str) -> Vec<Inline> {
    let mut parts = vec![];
    let mut rest = source;
    while let Some(a) = rest.find('`') {
        let Some(b) = rest[a + 1..].find('`') else { break };
        if b == 0 {
            parts.push(Inline { text: plain(&rest[..a + 2]), code: false });
            rest = &rest[a + 2..];
            continue;
        }
        parts.push(Inline { text: plain(&rest[..a]), code: false });
        parts.push(Inline { text: rest[a + 1..a + 1 + b].to_string(), code: true });
        rest = &rest[a + 2 + b..];
    }
    parts.push(Inline { text: plain(rest), code: false });
    parts.into_iter().filter(|p| !p.text.is_empty()).collect()
}

fn is_rule(line: &str) -> bool {
    line.len() >= 3 && (line.chars().all(|c| c == '-') || line.chars().all(|c| c == '*') || line.chars().all(|c| c == '_'))
}

fn list_item(line: &str) -> Option<&str> {
    for p in ["- ", "* ", "+ "] {
        if let Some(r) = line.strip_prefix(p) {
            return Some(r.trim_start());
        }
    }
    let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 {
        let r = &line[digits..];
        if let Some(r) = r.strip_prefix(". ").or_else(|| r.strip_prefix(") ")) {
            return Some(r.trim_start());
        }
    }
    None
}

/// The notes without the signed record that update checks read from them (crates/update). It is an HTML comment on one
/// line. A damaged one is left out too: to the end of its comment, as GitHub hides it, or of its line without a comment.
fn without_record(markdown: &str) -> String {
    const MARK: &str = "remote-release-record";
    let mut out = markdown.to_string();
    // ASCII lowercase keeps every byte offset.
    while let Some(mark) = out.to_ascii_lowercase().find(MARK) {
        let comment = out[..mark].rfind("<!--").filter(|&start| !out[start..mark].contains("-->"));
        let rest = &out[mark..];
        let (start, end) = match comment {
            Some(start) => (start, rest.find("-->").map(|i| i + 3)),
            None => (out[..mark].rfind(['\n', '\r']).map_or(0, |i| i + 1), rest.find(['\n', '\r'])),
        };
        out.replace_range(start..end.map_or(out.len(), |i| mark + i), "");
    }
    out
}

pub fn parse(markdown: &str) -> Vec<Block> {
    let mut blocks = vec![];
    let mut paragraph: Vec<String> = vec![];
    let mut list: Option<Vec<String>> = None;
    let flush = |blocks: &mut Vec<Block>, paragraph: &mut Vec<String>, list: &mut Option<Vec<String>>| {
        if !paragraph.is_empty() {
            blocks.push(Block::Paragraph(inline(&paragraph.join(" "))));
        }
        if let Some(l) = list.take() {
            if !l.is_empty() {
                blocks.push(Block::List(l.iter().map(|s| inline(s)).collect()));
            }
        }
        paragraph.clear();
    };
    for raw in without_record(markdown).replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let line = raw.trim();
        let hashes = line.chars().take_while(|c| *c == '#').count();
        let heading = (1..=6).contains(&hashes) && line[hashes..].starts_with(char::is_whitespace);
        if line.is_empty() || is_rule(line) || line.starts_with("<!--") {
            flush(&mut blocks, &mut paragraph, &mut list);
        } else if heading {
            flush(&mut blocks, &mut paragraph, &mut list);
            blocks.push(Block::Heading(inline(line[hashes..].trim())));
        } else if let Some(item) = list_item(line) {
            if !paragraph.is_empty() {
                flush(&mut blocks, &mut paragraph, &mut list);
            }
            list.get_or_insert_with(Vec::new).push(item.to_string());
        } else if list.is_some() && raw.starts_with("  ") {
            if let Some(last) = list.as_mut().and_then(|l| l.last_mut()) {
                last.push(' ');
                last.push_str(line);
            }
        } else {
            if list.is_some() {
                flush(&mut blocks, &mut paragraph, &mut list);
            }
            paragraph.push(line.to_string());
        }
    }
    flush(&mut blocks, &mut paragraph, &mut list);
    blocks
        .into_iter()
        .filter(|b| match b {
            Block::List(items) => !items.is_empty(),
            Block::Heading(t) | Block::Paragraph(t) => !t.is_empty(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes() {
        let b = parse("## Changes\n\n- Faster pairing\n- Clearer `consent` prompts\n\nFixes a **crash** when [the display](x) changes.");
        assert_eq!(b.len(), 3);
        assert!(matches!(&b[0], Block::Heading(t) if t[0].text == "Changes"));
        let Block::List(items) = &b[1] else { panic!() };
        assert_eq!(items[1][1], Inline { text: "consent".into(), code: true });
        let Block::Paragraph(p) = &b[2] else { panic!() };
        assert_eq!(p[0].text, "Fixes a crash when the display changes.");
    }

    #[test]
    fn the_signed_record_never_shows() {
        let notes = "## Changes\n\n- One\n- Two";
        let clean = parse(notes);
        for record in [
            "<!-- remote-release-record:QUJD -->",
            "<!-- remote-release-record:QUJD",
            "<!-- remote-release-record:QU\nJD -->",
            "<!-- remote-release-record:QU\n\nJD\n",
            "<!-- remote-release-record:QUJD -->\n<!-- remote-release-record:QUJD -->",
            "<!-- remote-release-record:QUJD\n<!-- remote-release-record:QUJD -->",
            "<!--remote-release-record:QUJD-->",
            "<!-- REMOTE-RELEASE-RECORD:QUJD -->",
            "<!--\nremote-release-record:QUJD\n-->",
            "    <!-- remote-release-record:QUJD -->",
            "remote-release-record:QUJD -->",
            "<!- remote-release-record:QUJD -->",
        ] {
            assert_eq!(parse(&format!("{notes}\n\n{record}\n")), clean, "{record}");
            assert_eq!(parse(&format!("{notes}\n\n{record}\n").replace('\n', "\r\n")), clean, "CRLF {record}");
        }
        assert_eq!(parse(&format!("<!-- remote-release-record:QUJD -->\n{notes}")), clean, "notes after it stay");
        assert_eq!(parse("Text é <!-- remote-release-record:QUJD --> more"), parse("Text é  more"));
        assert_eq!(parse("<!-- a -->\n<!-- remote-release-record:QUJD -->\ntext"), parse("text"));
        assert!(parse("<!-- remote-release-record:QUJD -->").is_empty(), "a release with no other notes");
        let fenced = format!("{:?}", parse("```\n<!-- remote-release-record:QUJD -->\n```\n\nText"));
        assert!(!fenced.contains("QUJD") && fenced.contains("Text"));
    }
}
