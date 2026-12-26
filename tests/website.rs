//! Guards the static website in `docs/`: every page has unique ids, every link and file it names
//! exists (links to ids included), pictures state their real size, and the documentation pages
//! share one shape. It only reads files: no browser and no network.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const SITE: &str = "https://aldosilvestre.github.io/sdeck-plus/";

/// The documentation pages, in the order of their navigation.
const GUIDE_PAGES: [&str; 7] = [
    "install.html",
    "controls.html",
    "models.html",
    "virtual-deck.html",
    "obs-plugins.html",
    "troubleshooting.html",
    "development.html",
];

fn docs() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs")
}

fn read(relative: &str) -> String {
    let path = docs().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

struct Tag {
    closing: bool,
    name: String,
    attributes: BTreeMap<String, String>,
}

impl Tag {
    fn get(&self, attribute: &str) -> Option<&str> {
        self.attributes.get(attribute).map(String::as_str)
    }

    fn has_class(&self, class: &str) -> bool {
        self.get("class")
            .is_some_and(|value| value.split_whitespace().any(|name| name == class))
    }

    fn opens(&self, name: &str) -> bool {
        !self.closing && self.name == name
    }
}

/// The tags of a hand-written page, in document order. Comments and the content of scripts and
/// styles are skipped.
fn tags(html: &str) -> Vec<Tag> {
    let mut tags = Vec::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        rest = &rest[open..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.split_once("-->").map_or("", |(_, tail)| tail);
            continue;
        }
        let (tag, tail) = read_tag(rest);
        rest = tail;
        let Some(tag) = tag else { continue };
        if !tag.closing && (tag.name == "script" || tag.name == "style") {
            let end = format!("</{}", tag.name);
            rest = rest.find(&end).map_or("", |at| &rest[at..]);
        }
        tags.push(tag);
    }
    tags
}

/// Reads the tag `input` starts with; `None` for a doctype or a lone `<`.
fn read_tag(input: &str) -> (Option<Tag>, &str) {
    let body = &input[1..];
    let (closing, body) = match body.strip_prefix('/') {
        Some(body) => (true, body),
        None => (false, body),
    };
    if !body.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return (None, &input[1..]);
    }
    let length = body
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(body.len());
    let name = body[..length].to_ascii_lowercase();
    let mut rest = &body[length..];
    let mut attributes = BTreeMap::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            break;
        }
        if let Some(tail) = rest.strip_prefix('>') {
            rest = tail;
            break;
        }
        let length = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/'))
            .unwrap_or(rest.len());
        let key = rest[..length].to_ascii_lowercase();
        rest = &rest[length..];
        let mut value = String::new();
        if let Some(tail) = rest.trim_start().strip_prefix('=') {
            let tail = tail.trim_start();
            if let Some(quote @ ('"' | '\'')) = tail.chars().next() {
                let (inner, after) = tail[1..]
                    .split_once(quote)
                    .expect("unterminated attribute value");
                value = inner.replace("&amp;", "&");
                rest = after;
            } else {
                let length = tail
                    .find(|c: char| c.is_whitespace() || c == '>')
                    .unwrap_or(tail.len());
                value = tail[..length].to_owned();
                rest = &tail[length..];
            }
        }
        attributes.insert(key, value);
    }
    let tag = Tag {
        closing,
        name,
        attributes,
    };
    (Some(tag), rest)
}

/// Every HTML page of the site, by file name.
fn pages() -> BTreeMap<String, Vec<Tag>> {
    std::fs::read_dir(docs())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".html"))
        .map(|name| {
            let parsed = tags(&read(&name));
            (name, parsed)
        })
        .collect()
}

fn ids(page: &[Tag]) -> impl Iterator<Item = &str> {
    page.iter().filter_map(|tag| tag.get("id"))
}

/// Whether `docs.html` is still the single long page the documentation pages are split from. A
/// documentation page that is not written yet is accepted as a link target only until then; once
/// it exists it is checked like any other.
fn split_in_progress(pages: &BTreeMap<String, Vec<Tag>>) -> bool {
    ids(&pages["docs.html"]).any(|id| id == "doc-content")
}

fn not_written_yet(pages: &BTreeMap<String, Vec<Tag>>, file: &str) -> bool {
    split_in_progress(pages) && GUIDE_PAGES.contains(&file) && !pages.contains_key(file)
}

/// The file and fragment a local address points at, seen from `page`; `None` for other sites.
fn local_target<'a>(page: &str, address: &'a str) -> Option<(String, &'a str)> {
    if ["https:", "http:", "mailto:", "data:"]
        .iter()
        .any(|scheme| address.starts_with(scheme))
    {
        return None;
    }
    let (path, fragment) = address.split_once('#').unwrap_or((address, ""));
    let path = path.split('?').next().unwrap_or_default();
    let file = match path {
        "" => page.to_owned(),
        _ => {
            // The 404 page is served from any depth, so it uses the site's absolute paths.
            let path = path.strip_prefix("/sdeck-plus/").unwrap_or(path);
            let path = path.strip_prefix("./").unwrap_or(path);
            if path.is_empty() || path.ends_with('/') {
                format!("{path}index.html")
            } else {
                path.to_owned()
            }
        }
    };
    Some((file, fragment))
}

fn report(problems: Vec<String>) {
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

#[test]
fn every_page_has_unique_ids() {
    let mut problems = Vec::new();
    for (name, page) in pages() {
        let mut seen = BTreeSet::new();
        for id in ids(&page) {
            if !seen.insert(id) {
                problems.push(format!("{name}: the id `{id}` is used twice"));
            }
        }
    }
    report(problems);
}

#[test]
fn every_local_link_and_file_exists() {
    let pages = pages();
    let mut problems = Vec::new();
    for (name, page) in &pages {
        for tag in page {
            for attribute in ["href", "src"] {
                let Some(address) = tag.get(attribute) else {
                    continue;
                };
                let Some((file, fragment)) = local_target(name, address) else {
                    continue;
                };
                if not_written_yet(&pages, &file) {
                    continue;
                }
                if !docs().join(&file).is_file() {
                    problems.push(format!("{name}: `{address}` names a missing file"));
                    continue;
                }
                if fragment.is_empty() {
                    continue;
                }
                if let Some(target) = pages.get(&file) {
                    if !ids(target).any(|id| id == fragment) {
                        problems.push(format!("{name}: `{address}`: {file} has no such id"));
                    }
                }
            }
        }
    }
    report(problems);
}

/// Width and height from a PNG's header.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    Some((number(16)?, number(20)?))
}

#[test]
fn every_picture_states_its_png_size() {
    let mut problems = Vec::new();
    let mut checked = 0;
    for (name, page) in pages() {
        for tag in page.iter().filter(|tag| tag.opens("img")) {
            let Some((file, _)) = tag.get("src").and_then(|src| local_target(&name, src)) else {
                continue;
            };
            if !file.ends_with(".png") {
                continue;
            }
            let Ok(bytes) = std::fs::read(docs().join(&file)) else {
                problems.push(format!("{name}: the picture {file} is missing"));
                continue;
            };
            let Some((width, height)) = png_size(&bytes) else {
                problems.push(format!("{name}: {file} is not a PNG"));
                continue;
            };
            checked += 1;
            let stated = (tag.get("width"), tag.get("height"));
            let real = (width.to_string(), height.to_string());
            if stated != (Some(real.0.as_str()), Some(real.1.as_str())) {
                problems.push(format!(
                    "{name}: {file} is {width}x{height} but the page states {stated:?}"
                ));
            }
        }
    }
    assert!(checked > 0, "no picture was checked");
    report(problems);
}

/// The tags inside the first element for which `is_start` holds.
fn inside(page: &[Tag], is_start: impl Fn(&Tag) -> bool) -> &[Tag] {
    let Some(start) = page.iter().position(|tag| !tag.closing && is_start(tag)) else {
        return &[];
    };
    let name = &page[start].name;
    let mut depth = 0;
    for (offset, tag) in page[start..].iter().enumerate() {
        if &tag.name == name {
            if tag.closing {
                depth -= 1;
            } else {
                depth += 1;
            }
            if depth == 0 {
                return &page[start + 1..start + offset];
            }
        }
    }
    &[]
}

/// The icons `site.js` draws by name, which every documentation page must define. Names built
/// at run time (the landing page's device demo) are not icon ids and are skipped.
fn script_symbols() -> BTreeSet<String> {
    read("assets/site.js")
        .split("href=\"#")
        .skip(1)
        .filter_map(|rest| rest.split_once('"'))
        .filter(|(symbol, _)| symbol.starts_with("i-"))
        .map(|(symbol, _)| symbol.to_owned())
        .collect()
}

fn check_metadata(name: &str, html: &str, page: &[Tag], problems: &mut Vec<String>) {
    let url = format!("{SITE}{name}");
    let title = html
        .split_once("<title>")
        .and_then(|(_, rest)| rest.split_once("</title>"))
        .map(|(title, _)| title.trim());
    if !title.is_some_and(|title| title.ends_with(" · sdeck-plus documentation")) {
        problems.push(format!(
            "{name}: the title must end in ` · sdeck-plus documentation`"
        ));
    }
    let meta = |key: &str| {
        page.iter()
            .filter(|tag| tag.opens("meta"))
            .find(|tag| tag.get("name") == Some(key) || tag.get("property") == Some(key))
            .and_then(|tag| tag.get("content"))
            .unwrap_or_default()
    };
    for key in [
        "description",
        "og:title",
        "og:description",
        "og:image",
        "twitter:card",
        "twitter:title",
        "twitter:description",
    ] {
        if meta(key).is_empty() {
            problems.push(format!("{name}: the meta `{key}` is missing"));
        }
    }
    if meta("og:url") != url {
        problems.push(format!("{name}: og:url must be {url}"));
    }
    let canonical = page
        .iter()
        .find(|tag| tag.opens("link") && tag.get("rel") == Some("canonical"))
        .and_then(|tag| tag.get("href"));
    if canonical != Some(url.as_str()) {
        problems.push(format!("{name}: the canonical link must be {url}"));
    }
}

fn check_shape(name: &str, page: &[Tag], problems: &mut Vec<String>) {
    let mut problem = |text: String| problems.push(format!("{name}: {text}"));
    let headings = page.iter().filter(|tag| tag.opens("h1")).count();
    if headings != 1 {
        problem(format!("{headings} <h1>, not one"));
    }

    let navigation = inside(page, |tag| tag.attributes.contains_key("data-search-pages"));
    let links: Vec<&Tag> = navigation.iter().filter(|tag| tag.opens("a")).collect();
    let listed: Vec<&str> = links.iter().filter_map(|tag| tag.get("href")).collect();
    if listed != GUIDE_PAGES {
        problem(format!("the page navigation lists {listed:?}"));
    }
    let current: Vec<&str> = links
        .iter()
        .filter(|tag| tag.get("aria-current") == Some("page"))
        .filter_map(|tag| tag.get("href"))
        .collect();
    if current != [name] {
        problem(format!("the page marked as current is {current:?}"));
    }

    // The skip link and the search rely on these.
    let article = page.iter().any(|tag| {
        tag.opens("article") && tag.has_class("guide-article") && tag.get("id") == Some("content")
    });
    if !article || !page.iter().any(|tag| tag.has_class("lead")) {
        problem("needs <article class=\"guide-article\" id=\"content\"> with a .lead".into());
    }

    let sections: Vec<&Tag> = page
        .iter()
        .filter(|tag| tag.opens("section") && tag.has_class("topic"))
        .collect();
    if sections.is_empty() {
        problem("no section".into());
    }
    let mut anchors = Vec::new();
    for section in &sections {
        let Some(id) = section.get("id") else {
            problem("a section without an id".into());
            continue;
        };
        anchors.push(format!("#{id}"));
        let label = format!("{id}-q");
        let titled = section.get("aria-labelledby") == Some(label.as_str())
            && page
                .iter()
                .any(|tag| tag.opens("h2") && tag.get("id") == Some(label.as_str()));
        if !titled {
            problem(format!("section `{id}` needs a heading with id `{label}`"));
        }
    }
    let contents = inside(page, |tag| {
        tag.name == "nav" && tag.get("aria-label") == Some("On this page")
    });
    let followed: Vec<&str> = contents
        .iter()
        .filter(|tag| tag.opens("a"))
        .filter_map(|tag| tag.get("href"))
        .collect();
    if followed != anchors {
        problem(format!(
            "`On this page` lists {followed:?}, the sections are {anchors:?}"
        ));
    }

    let folds: Vec<&Tag> = page
        .iter()
        .filter(|tag| tag.opens("details") && tag.has_class("more"))
        .collect();
    let titles = page
        .iter()
        .filter(|tag| tag.has_class("more-title"))
        .count();
    if folds.iter().any(|fold| fold.get("id").is_none()) || folds.len() != titles {
        problem("every fold needs an id and a .more-title".into());
    }

    if !ids(page).any(|id| id == "guide-search") {
        problem("no search field".into());
    }
    let symbols: BTreeSet<&str> = ids(page).collect();
    for symbol in script_symbols() {
        if !symbols.contains(symbol.as_str()) {
            problem(format!("the sprite lacks `{symbol}`, which site.js draws"));
        }
    }
}

#[test]
fn the_documentation_pages_share_one_shape() {
    let pages = pages();
    let mut problems = Vec::new();
    for name in GUIDE_PAGES {
        let Some(page) = pages.get(name) else {
            if !not_written_yet(&pages, name) {
                problems.push(format!("{name}: missing"));
            }
            continue;
        };
        if !page
            .iter()
            .any(|tag| tag.opens("body") && tag.has_class("guide-page"))
        {
            problems.push(format!("{name}: <body> needs the class `guide-page`"));
        }
        check_metadata(name, &read(name), page, &mut problems);
        check_shape(name, page, &mut problems);
    }
    // At least the first page exists, so the checks above never pass on nothing.
    assert!(pages.contains_key(GUIDE_PAGES[0]), "no documentation page");
    report(problems);
}

/// The `"old-id": "page.html#id"` rows of the forwarding table in `site.js`.
fn forwarding_table() -> Vec<(String, String)> {
    let script = read("assets/site.js");
    let table = script
        .split_once("/* forward:begin */")
        .and_then(|(_, rest)| rest.split_once("/* forward:end */"))
        .map(|(table, _)| table)
        .expect("site.js keeps the forwarding table between its two markers");
    table
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('"'))
        .map(|line| {
            let row: Vec<&str> = line.split('"').collect();
            assert!(
                row.len() >= 5,
                "a forwarding row is `\"id\": \"page#id\",`: {line}"
            );
            (row[1].to_owned(), row[3].to_owned())
        })
        .collect()
}

#[test]
fn the_forwarding_table_leads_to_real_sections() {
    let pages = pages();
    let home: BTreeSet<&str> = ids(&pages["docs.html"]).collect();
    let switched_on = pages["docs.html"]
        .iter()
        .any(|tag| tag.opens("body") && tag.attributes.contains_key("data-forward"));
    let mut problems = Vec::new();
    let table = forwarding_table();
    for (old, new) in &table {
        let (file, fragment) = new.split_once('#').unwrap_or((new, ""));
        if !GUIDE_PAGES.contains(&file) {
            problems.push(format!("`{old}`: {file} is not a documentation page"));
            continue;
        }
        if switched_on && home.contains(old.as_str()) {
            problems.push(format!("`{old}` is still an id of docs.html"));
        }
        if let Some(target) = pages.get(file) {
            if !fragment.is_empty() && !ids(target).any(|id| id == fragment) {
                problems.push(format!("`{old}`: {file} has no id `{fragment}`"));
            }
        }
    }
    if switched_on {
        if table.is_empty() {
            problems.push("forwarding is on with an empty table".into());
        }
        for name in GUIDE_PAGES {
            if !pages.contains_key(name) {
                problems.push(format!("forwarding is on but {name} does not exist"));
            }
        }
    }
    report(problems);
}
