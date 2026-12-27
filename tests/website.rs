//! Guards the static website in `docs/`: every page has unique ids, every link and file it names
//! exists (links to ids included), pictures state their real size, the documentation pages share
//! one shape, their home leads to each of them and every old address still leads to its content.
//! It only reads files: no browser and no network.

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

fn title(html: &str) -> &str {
    html.split_once("<title>")
        .and_then(|(_, rest)| rest.split_once("</title>"))
        .map_or("", |(title, _)| title.trim())
}

fn check_metadata(name: &str, page: &[Tag], problems: &mut Vec<String>) {
    let url = format!("{SITE}{name}");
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
            problems.push(format!("{name}: missing"));
            continue;
        };
        if !page
            .iter()
            .any(|tag| tag.opens("body") && tag.has_class("guide-page"))
        {
            problems.push(format!("{name}: <body> needs the class `guide-page`"));
        }
        if !title(&read(name)).ends_with(" · sdeck-plus documentation") {
            problems.push(format!(
                "{name}: the title must end in ` · sdeck-plus documentation`"
            ));
        }
        check_metadata(name, page, &mut problems);
        check_shape(name, page, &mut problems);
    }
    report(problems);
}

// ---- the documentation home ------------------------------------------------------------------

/// The sections a reader looks for by name; the home links to each.
const LOOKED_FOR: [&str; 7] = [
    "controls.html#autosave",
    "controls.html#live-information",
    "controls.html#multi-action",
    "controls.html#timers",
    "install.html#backup",
    "install.html#updates",
    "troubleshooting.html#not-detected",
];

#[test]
fn the_home_asks_what_to_do_and_searches_every_page() {
    let page = tags(&read("docs.html"));
    let mut problems = Vec::new();
    check_metadata("docs.html", &page, &mut problems);
    if !title(&read("docs.html")).starts_with("sdeck-plus documentation") {
        problems.push("docs.html: the title must name the sdeck-plus documentation".into());
    }
    let body = page.iter().find(|tag| tag.opens("body"));
    if !body.is_some_and(|tag| tag.has_class("guide-page")) {
        problems.push("docs.html: <body> needs the class `guide-page`".into());
    }
    if page.iter().filter(|tag| tag.opens("h1")).count() != 1 {
        problems.push("docs.html: not exactly one <h1>".into());
    }
    let article = page.iter().any(|tag| {
        tag.opens("article") && tag.has_class("guide-article") && tag.get("id") == Some("content")
    });
    if !article {
        problems.push("docs.html: needs <article class=\"guide-article\" id=\"content\">".into());
    }
    if !ids(&page).any(|id| id == "guide-search") {
        problems.push("docs.html: no search field".into());
    }
    let symbols: BTreeSet<&str> = ids(&page).collect();
    for symbol in script_symbols() {
        if !symbols.contains(symbol.as_str()) {
            problems.push(format!(
                "docs.html: the sprite lacks `{symbol}`, which site.js draws"
            ));
        }
    }

    // Search reads the pages the marked list links to, and names each after its first link.
    let doors = inside(&page, |tag| {
        tag.attributes.contains_key("data-search-pages")
    });
    let mut searched: Vec<&str> = Vec::new();
    for link in doors.iter().filter(|tag| tag.opens("a")) {
        let address = link.get("href").unwrap_or_default();
        let file = address.split('#').next().unwrap_or_default();
        if !searched.contains(&file) {
            searched.push(file);
            if address != file {
                problems.push(format!(
                    "docs.html: the first link to {file} must be the page itself, not {address}"
                ));
            }
        }
    }
    if searched != GUIDE_PAGES {
        problems.push(format!("docs.html: search would read {searched:?}"));
    }
    for address in LOOKED_FOR {
        if !doors.iter().any(|tag| tag.get("href") == Some(address)) {
            problems.push(format!("docs.html: no door leads to {address}"));
        }
    }
    report(problems);
}

// ---- old addresses ---------------------------------------------------------------------------

/// Every id of the single long `docs.html` that named content: other sites, documents and the
/// landing page may link to any of them.
const OLD_IDS: [&str; 59] = [
    "site-nav",
    "main",
    "doc-title",
    "install",
    "install-title",
    "install-details",
    "requirements",
    "devices",
    "devices-title",
    "device-models",
    "device-plus",
    "device-plus-xl",
    "device-classic",
    "device-xl",
    "device-mini",
    "device-neo",
    "device-virtual",
    "device-detection",
    "device-data",
    "device-registry",
    "configuration",
    "configuration-title",
    "getting-around",
    "studio-editor",
    "configure",
    "autosave",
    "first-run",
    "connection-status",
    "controls-and-actions",
    "page-return",
    "multi-action",
    "live-information",
    "touch-strip",
    "merged-sections",
    "touchscreen-data",
    "profiles-pages-folders",
    "sidebar",
    "page-names",
    "automatic-switching",
    "appearance",
    "button-text",
    "obs-studio",
    "plugins",
    "plugin-remove",
    "plugin-images",
    "plugin-presets",
    "virtual-deck",
    "data-tray-lifecycle",
    "development",
    "development-title",
    "dev-checks",
    "dev-screenshots",
    "dev-simulated",
    "dev-virtual-deck",
    "dev-device-checks",
    "dev-event-api",
    "dev-plugins",
    "dev-code",
    "live-status",
];

/// Ids of the old page's own furniture (its search, contents list and frame): they named no
/// content, so an address with one just opens the home.
const OLD_PAGE_FURNITURE: [&str; 5] = [
    "doc-search",
    "search-status",
    "toc",
    "doc-content",
    "no-results",
];

/// Old ids the home still has for its own frame: their address just stays there.
const STILL_ON_THE_HOME: [&str; 4] = ["site-nav", "main", "doc-title", "live-status"];

/// The `"old-id": "page.html#id"` rows of the forwarding table in a script or a page.
fn forwarding_table(file: &str) -> Vec<(String, String)> {
    let text = read(file);
    let table = text
        .split_once("/* forward:begin */")
        .and_then(|(_, rest)| rest.split_once("/* forward:end */"))
        .map(|(table, _)| table)
        .unwrap_or_else(|| panic!("{file} keeps its forwarding table between two markers"));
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

/// Every row of a forwarding table must name a section of a documentation page.
fn check_targets(
    table: &[(String, String)],
    pages: &BTreeMap<String, Vec<Tag>>,
    problems: &mut Vec<String>,
) {
    let mut seen = BTreeSet::new();
    for (old, new) in table {
        if !seen.insert(old) {
            problems.push(format!("`{old}` is forwarded twice"));
        }
        let (file, fragment) = new.split_once('#').unwrap_or((new, ""));
        if !GUIDE_PAGES.contains(&file) {
            problems.push(format!("`{old}`: {file} is not a documentation page"));
            continue;
        }
        let found = pages
            .get(file)
            .is_some_and(|target| ids(target).any(|id| id == fragment));
        if !found {
            problems.push(format!("`{old}`: {file} has no id `{fragment}`"));
        }
    }
}

/// The doors of the home: the page each one's title leads to, and the ids inside it.
fn doors(home: &[Tag]) -> Vec<(&str, Vec<&str>)> {
    (0..home.len())
        .filter(|&at| home[at].opens("li") && home[at].has_class("door"))
        .map(|at| {
            let door = inside(&home[at..], |tag| tag.has_class("door"));
            let title = door
                .iter()
                .skip_while(|tag| !tag.opens("h2"))
                .find(|tag| tag.opens("a"))
                .and_then(|tag| tag.get("href"))
                .unwrap_or_default();
            (title, ids(door).collect())
        })
        .collect()
}

#[test]
fn the_forwarding_table_leads_to_real_sections() {
    let pages = pages();
    let home = &pages["docs.html"];
    let doors = doors(home);
    let mut problems = Vec::new();
    if !pages["docs.html"]
        .iter()
        .any(|tag| tag.opens("body") && tag.attributes.contains_key("data-forward"))
    {
        problems.push("docs.html: <body> needs `data-forward`".into());
    }
    let table = forwarding_table("assets/site.js");
    check_targets(&table, &pages, &mut problems);
    for (old, new) in &table {
        // Without JavaScript the old address opens the home: the id is its target there,
        // beside the link to the page that now has the content.
        let file = new.split('#').next().unwrap_or_default();
        let stands = ids(home).filter(|id| id == old).count();
        let beside = doors
            .iter()
            .any(|(title, held)| *title == file && held.contains(&old.as_str()));
        if stands != 1 || !beside {
            problems.push(format!(
                "`{old}`: docs.html must hold this id once, in the door to {file} (found {stands}, in that door: {beside})"
            ));
        }
        if !OLD_IDS.contains(&old.as_str()) {
            problems.push(format!("`{old}` was never an id of docs.html"));
        }
    }
    report(problems);
}

#[test]
fn every_id_of_the_old_documentation_page_still_leads_somewhere() {
    let pages = pages();
    let home: BTreeSet<&str> = ids(&pages["docs.html"]).collect();
    let table: BTreeMap<String, String> = forwarding_table("assets/site.js").into_iter().collect();
    let mut problems = Vec::new();
    assert_eq!(
        OLD_IDS.len() + OLD_PAGE_FURNITURE.len(),
        64,
        "the old page had 64 ids"
    );
    for old in OLD_IDS {
        // The home holds a target for every forwarded id too, so being there is not enough.
        if STILL_ON_THE_HOME.contains(&old) {
            if !home.contains(old) {
                problems.push(format!("`{old}` is not on the home"));
            }
        } else if !table.contains_key(old) {
            problems.push(format!("`{old}` is not in the forwarding table"));
        }
    }
    report(problems);
}

#[test]
fn an_old_id_keeps_its_name_on_its_new_page() {
    const ALIASES: [(&str, &str); 5] = [
        ("install-title", "install"),
        ("install-details", "install"),
        ("devices-title", "devices"),
        ("configuration-title", "configuration"),
        ("development-title", "development"),
    ];
    let mut problems = Vec::new();
    for (old, new) in forwarding_table("assets/site.js") {
        let wanted = ALIASES
            .iter()
            .find(|(alias, _)| *alias == old)
            .map_or(old.as_str(), |(_, id)| id);
        if new.split_once('#').map(|(_, id)| id) != Some(wanted) {
            problems.push(format!("`{old}` leads to {new}, not to `#{wanted}`"));
        }
    }
    report(problems);
}

/// The lines of code that follow a forwarding table, without comments.
fn code_after_table(file: &str) -> Vec<String> {
    let text = read(file);
    let (_, mut rest) = text
        .split_once("/* forward:end */")
        .unwrap_or_else(|| panic!("{file} keeps its forwarding table between two markers"));
    let mut code = String::new();
    while let Some((before, comment)) = rest.split_once("/*") {
        code.push_str(before);
        rest = comment.split_once("*/").map_or("", |(_, after)| after);
    }
    code.push_str(rest);
    code.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("//"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_forwarding_tables_are_still_used() {
    let script = code_after_table("assets/site.js");
    let landing = code_after_table("index.html");
    let mut problems = Vec::new();
    for (file, code, wanted) in [
        (
            "assets/site.js",
            &script,
            "if (forwardOldAddress()) return;",
        ),
        (
            "assets/site.js",
            &script,
            "window.addEventListener(\"hashchange\", forwardOldAddress);",
        ),
        ("assets/site.js", &script, "location.replace("),
        ("index.html", &landing, "location.replace("),
    ] {
        if !code.iter().any(|line| line.starts_with(wanted)) {
            problems.push(format!("{file}: `{wanted}` is gone"));
        }
    }
    let loaded = tags(&read("docs.html"))
        .iter()
        .any(|tag| tag.opens("script") && tag.get("src") == Some("assets/site.js"));
    if !loaded {
        problems.push("docs.html does not load assets/site.js, which forwards".into());
    }
    report(problems);
}

/// The old "Data, tray and lifecycle" group now opens the data files, which lead to the rest.
#[test]
fn the_data_files_lead_to_what_their_old_group_covered() {
    let page = tags(&read("development.html"));
    let section = inside(&page, |tag| tag.get("id") == Some("data-files"));
    let mut problems = Vec::new();
    for address in [
        "install.html#tray",
        "install.html#updates",
        "install.html#backup",
    ] {
        if !section.iter().any(|tag| tag.get("href") == Some(address)) {
            problems.push(format!(
                "development.html#data-files does not link to {address}"
            ));
        }
    }
    report(problems);
}

#[test]
fn the_landing_page_forwards_its_old_anchors_in_one_step() {
    let pages = pages();
    let script: BTreeMap<String, String> = forwarding_table("assets/site.js").into_iter().collect();
    let table = forwarding_table("index.html");
    let mut problems = Vec::new();
    check_targets(&table, &pages, &mut problems);
    for (old, new) in &table {
        // An id the old docs.html had goes where that page's own address goes.
        if let Some(there) = script.get(old) {
            if there != new {
                problems.push(format!("`{old}`: index.html says {new}, site.js {there}"));
            }
        }
    }
    // The anchors the landing page has always sent to the documentation.
    for old in [
        "configuration",
        "development",
        "getting-around",
        "controls-and-actions",
        "touch-strip",
        "profiles-pages-folders",
        "appearance",
        "obs-studio",
        "data-tray-lifecycle",
        "install-details",
        "requirements",
        "device-access",
    ] {
        if !table.iter().any(|(id, _)| id == old) {
            problems.push(format!("index.html no longer forwards `#{old}`"));
        }
    }
    report(problems);
}

// ---- what others read ------------------------------------------------------------------------

#[test]
fn the_links_the_documents_publish_reach_the_site() {
    let pages = pages();
    let mut problems = Vec::new();
    for name in ["README.md", "DEVICES.md", "docs/plugins.md"] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(name);
        let text = std::fs::read_to_string(path).unwrap();
        let published = text.split(SITE).skip(1).map(|rest| (rest, "index.html"));
        let relative = text
            .split("](")
            .skip(1)
            .filter(|rest| name == "docs/plugins.md" && !rest.starts_with("http"))
            .map(|rest| (rest, "plugins.md"));
        for (rest, from) in published.chain(relative) {
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, ')' | '>' | '`' | '"'))
                .unwrap_or(rest.len());
            let address = rest[..end].trim_end_matches(['.', ',']);
            let Some((file, fragment)) = local_target(from, address) else {
                continue;
            };
            if !file.ends_with(".html") {
                continue;
            }
            let found = pages
                .get(&file)
                .is_some_and(|target| fragment.is_empty() || ids(target).any(|id| id == fragment));
            if !found {
                problems.push(format!("{name}: `{address}` leads nowhere"));
            }
        }
    }
    report(problems);
}

#[test]
fn every_page_names_its_own_address_as_canonical() {
    let mut problems = Vec::new();
    for (name, page) in pages() {
        // The "not found" page has no address of its own.
        if name == "404.html" {
            continue;
        }
        let address = match name.as_str() {
            "index.html" => SITE.to_owned(),
            name => format!("{SITE}{name}"),
        };
        let stated: Vec<&str> = page
            .iter()
            .filter(|tag| tag.opens("link") && tag.get("rel") == Some("canonical"))
            .filter_map(|tag| tag.get("href"))
            .collect();
        if stated != [address.as_str()] {
            problems.push(format!(
                "{name}: the canonical link must be {address}, not {stated:?}"
            ));
        }
    }
    report(problems);
}

#[test]
fn the_landing_page_states_the_version_of_this_release() {
    let wanted = format!("\"softwareVersion\": \"{}\"", env!("CARGO_PKG_VERSION"));
    assert!(
        read("index.html").contains(&wanted),
        "index.html must say {wanted}, as Cargo.toml does"
    );
}

// ---- shared text -----------------------------------------------------------------------------

/// The code blocks of a page that install the udev rule.
fn udev_commands(file: &str) -> Vec<String> {
    read(file)
        .split("<pre><code>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</code></pre>"))
        .map(|(code, _)| code.to_owned())
        .filter(|code| code.contains("udevadm"))
        .collect()
}

#[test]
fn both_pages_give_the_same_udev_commands() {
    let install = udev_commands("install.html");
    assert_eq!(
        install.len(),
        1,
        "install.html gives the udev commands once"
    );
    assert!(install[0].contains("udev/70-sdeck.rules"));
    assert_eq!(
        udev_commands("troubleshooting.html"),
        install,
        "troubleshooting.html must give the commands of install.html, unchanged"
    );
}

#[test]
fn the_sitemap_lists_every_page_and_only_pages_that_exist() {
    let sitemap = read("sitemap.xml");
    let listed: BTreeSet<String> = sitemap
        .split("<loc>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</loc>"))
        .map(|(address, _)| {
            let path = address.strip_prefix(SITE).expect("an address of this site");
            match path {
                "" => "index.html".to_owned(),
                path => path.to_owned(),
            }
        })
        .collect();
    let mut expected: BTreeSet<String> = pages().into_keys().collect();
    // The "not found" page is not an address to index.
    expected.remove("404.html");
    assert_eq!(listed, expected);
}
