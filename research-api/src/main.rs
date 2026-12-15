use axum::{
    extract::Request,
    http::StatusCode,
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::{Duration, Instant};
use tracing::{info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

const DEFAULT_SCRAPE_MAX_CHARS: usize = 24_000;
const MAX_ALTERNATE_FORMAT_CANDIDATES: usize = 4;
const MIN_SUBSTANTIVE_CHARS: usize = 80;

#[derive(Debug, Deserialize)]
pub struct ResearchRequest {
    pub query: String,
    pub tier: Option<f32>,
    pub history: Option<serde_json::Value>,
    #[serde(default = "default_max_results")]
    pub max_results: usize,
    pub expected_records: Option<usize>,
}

fn default_max_results() -> usize {
    5
}

fn default_try_alternate_formats() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ResearchResult {
    pub source: String,
    pub title: String,
    pub summary: String,
    pub url: String,
    pub relevance_score: f32,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RetrievalAttemptLog {
    pub format: String,
    pub url: String,
    pub provider: String,
    pub is_alternate_format: bool,
    pub request_attempted: bool,
    pub source_loaded: bool,
    pub extraction_succeeded: bool,
    pub http_status: Option<u16>,
    pub content_type: Option<String>,
    pub bytes_loaded: usize,
    pub extracted_chars: usize,
    pub extracted_records: Option<usize>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RetrievalDiagnostics {
    pub browsing_available: bool,
    pub browsing_backends: Vec<String>,
    pub request_attempted: bool,
    pub source_loaded: bool,
    pub extraction_succeeded: bool,
    pub failure_stage: Option<String>,
    pub failure_reason: Option<String>,
    pub selected_format: Option<String>,
    pub selected_url: Option<String>,
    pub alternate_formats_tried: Vec<RetrievalAttemptLog>,
    pub attempts: Vec<RetrievalAttemptLog>,
    pub expected_records: Option<usize>,
    pub verified_records_count: Option<usize>,
    pub missing_records_count: Option<usize>,
    pub partial_results_available: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ResearchResponse {
    pub query: String,
    pub results: Vec<ResearchResult>,
    pub total_results: usize,
    pub search_time: f32,
    pub diagnostics: RetrievalDiagnostics,
}

#[derive(Debug, Deserialize)]
pub struct ScrapeRequest {
    pub url: String,
    pub expected_records: Option<usize>,
    pub max_chars: Option<usize>,
    #[serde(default = "default_try_alternate_formats")]
    pub try_alternate_formats: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ScrapeResponse {
    pub success: bool,
    pub result: Option<ResearchResult>,
    pub partial_result: Option<ResearchResult>,
    pub error: Option<String>,
    pub diagnostics: RetrievalDiagnostics,
}

lazy_static::lazy_static! {
    static ref STRIP_WORDS: HashSet<&'static str> = [
        "how", "does", "do", "did", "what", "why", "when", "where", "who", "which",
        "is", "are", "was", "were", "can", "could", "would", "should", "will",
        "the", "a", "an", "of", "in", "on", "at", "to", "for", "with", "about",
        "please", "tell", "me", "give", "explain", "describe", "work", "works",
        "mean", "means", "happen", "happens", "make", "makes", "cause", "causes",
        "i", "you", "we", "they", "it", "that", "this",
    ].iter().cloned().collect();

    static ref NON_ALPHANUM: Regex = Regex::new(r"[^\w\s]").unwrap();
    static ref SCRIPT_STYLE_RE: Regex = Regex::new(r"(?is)<(?:script|style|noscript|svg)[^>]*>.*?</(?:script|style|noscript|svg)>").unwrap();
    static ref HTML_TAG_RE: Regex = Regex::new(r"(?is)<[^>]+>").unwrap();
    static ref HTML_TITLE_RE: Regex = Regex::new(r"(?is)<title[^>]*>(.*?)</title>").unwrap();
    static ref HTML_HREF_RE: Regex = Regex::new(r#"(?is)<a\b[^>]*\bhref\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>]+))[^>]*>(.*?)</a>"#).unwrap();
    static ref HTML_TR_RE: Regex = Regex::new(r"(?is)<tr\b[^>]*>(.*?)</tr>").unwrap();
    static ref HTML_TD_RE: Regex = Regex::new(r"(?is)<td\b").unwrap();
    static ref WHITESPACE_RE: Regex = Regex::new(r"[ \t\r\f]+").unwrap();
    static ref MULTI_NEWLINE_RE: Regex = Regex::new(r"\n{3,}").unwrap();
    static ref PDF_TEXT_PAREN_RE: Regex = Regex::new(r"\(([^()\\]{3,200})\)").unwrap();
}

fn extract_key_terms(query: &str) -> String {
    let lower = query.to_lowercase();
    let cleaned = NON_ALPHANUM.replace_all(&lower, " ");
    let words: Vec<&str> = cleaned
        .split_whitespace()
        .filter(|w| !STRIP_WORDS.contains(w) && w.len() > 2)
        .collect();

    if words.is_empty() {
        query.to_string()
    } else {
        words.join(" ")
    }
}

fn decode_basic_html_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}

fn truncate_clean(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars).collect();
    if let Some(pos) = out.rfind('\n') {
        if pos > max_chars / 2 {
            out.truncate(pos);
        }
    }
    out.push_str("\n...[truncated]");
    out
}

fn parse_url_parts(url: &str) -> Option<(String, String, String)> {
    let trimmed = url.trim();
    let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        ("https".to_string(), r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        ("http".to_string(), r)
    } else {
        return None;
    };
    let rest_no_frag = rest.split('#').next().unwrap_or(rest);
    let (authority, path_and_query) = match rest_no_frag.find('/') {
        Some(idx) => (&rest_no_frag[..idx], &rest_no_frag[idx..]),
        None => (rest_no_frag, "/"),
    };
    if authority.is_empty() {
        return None;
    }
    Some((scheme, authority.to_string(), path_and_query.to_string()))
}

fn host_without_port(authority: &str) -> String {
    let host = authority.split('@').last().unwrap_or(authority);
    if host.starts_with('[') {
        host.split(']').next().unwrap_or(host).trim_start_matches('[').to_lowercase()
    } else {
        host.split(':').next().unwrap_or(host).to_lowercase()
    }
}

fn is_url_allowed(url: &str, allow_local: bool) -> Result<(), String> {
    let (_scheme, authority, _path) =
        parse_url_parts(url).ok_or_else(|| "URL must start with http:// or https://".to_string())?;
    let host = host_without_port(&authority);
    if allow_local {
        return Ok(());
    }
    if host == "localhost"
        || host == "127.0.0.1"
        || host == "::1"
        || host == "0.0.0.0"
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
    {
        return Err(format!("Refusing to fetch private/local host '{}'", host));
    }
    if let Some(rest) = host.strip_prefix("172.") {
        if let Some(second_octet) = rest.split('.').next().and_then(|s| s.parse::<u8>().ok()) {
            if (16..=31).contains(&second_octet) {
                return Err(format!("Refusing to fetch private host '{}'", host));
            }
        }
    }
    Ok(())
}

fn resolve_relative_url(base_url: &str, href: &str) -> Option<String> {
    let raw = decode_basic_html_entities(href.trim());
    if raw.is_empty()
        || raw.starts_with('#')
        || raw.starts_with("javascript:")
        || raw.starts_with("mailto:")
        || raw.starts_with("tel:")
        || raw.starts_with("data:")
    {
        return None;
    }
    let clean = raw.split('#').next().unwrap_or(&raw).trim();
    if clean.starts_with("http://") || clean.starts_with("https://") {
        return Some(clean.to_string());
    }
    let (scheme, authority, base_path_query) = parse_url_parts(base_url)?;
    if clean.starts_with("//") {
        return Some(format!("{}:{}", scheme, clean));
    }
    if clean.starts_with('/') {
        return Some(format!("{}://{}{}", scheme, authority, clean));
    }
    let base_path = base_path_query.split('?').next().unwrap_or("/");
    let dir = match base_path.rfind('/') {
        Some(idx) => &base_path[..=idx],
        None => "/",
    };
    Some(format!("{}://{}{}{}", scheme, authority, dir, clean))
}

fn is_same_official_origin(primary_url: &str, candidate_url: &str) -> bool {
    let p = match parse_url_parts(primary_url) {
        Some(v) => v,
        None => return false,
    };
    let c = match parse_url_parts(candidate_url) {
        Some(v) => v,
        None => return false,
    };
    let p_host = host_without_port(&p.1);
    let c_host = host_without_port(&c.1);
    if p_host == c_host {
        return true;
    }
    // Allow official subdomains sharing a parent government/institutional domain (e.g. assets.publishing.service.gov.uk & www.gov.uk)
    let p_parts: Vec<&str> = p_host.split('.').collect();
    let c_parts: Vec<&str> = c_host.split('.').collect();
    if p_parts.len() >= 2 && c_parts.len() >= 2 {
        let p_tail2 = format!("{}.{}", p_parts[p_parts.len() - 2], p_parts[p_parts.len() - 1]);
        let c_tail2 = format!("{}.{}", c_parts[c_parts.len() - 2], c_parts[c_parts.len() - 1]);
        if p_tail2 == c_tail2 && !matches!(p_tail2.as_str(), "co.uk" | "gov.uk" | "org.uk" | "com.au" | "gov.au") {
            return true;
        }
        if p_parts.len() >= 3 && c_parts.len() >= 3 {
            let p_tail3 = format!(
                "{}.{}.{}",
                p_parts[p_parts.len() - 3],
                p_parts[p_parts.len() - 2],
                p_parts[p_parts.len() - 1]
            );
            let c_tail3 = format!(
                "{}.{}.{}",
                c_parts[c_parts.len() - 3],
                c_parts[c_parts.len() - 2],
                c_parts[c_parts.len() - 1]
            );
            if p_tail3 == c_tail3 {
                return true;
            }
        }
        // Specific official GOV.UK asset host support
        if (p_host == "www.gov.uk" || p_host.ends_with(".gov.uk"))
            && (c_host == "www.gov.uk" || c_host.ends_with(".publishing.service.gov.uk") || c_host.ends_with(".gov.uk"))
        {
            return true;
        }
    }
    false
}

fn infer_format(url: &str, content_type: Option<&str>) -> String {
    if let Some(ct) = content_type {
        let lower = ct.to_lowercase();
        if lower.contains("application/pdf") {
            return "pdf".to_string();
        }
        if lower.contains("text/csv") || lower.contains("application/csv") {
            return "csv".to_string();
        }
        if lower.contains("tab-separated-values") {
            return "tsv".to_string();
        }
        if lower.contains("application/json") || lower.contains("+json") {
            return "json".to_string();
        }
        if lower.contains("xml") {
            return "xml".to_string();
        }
        if lower.contains("text/html") || lower.contains("application/xhtml") {
            return "html".to_string();
        }
        if lower.contains("text/plain") {
            return "text".to_string();
        }
    }
    let path_only = url
        .split('#')
        .next()
        .unwrap_or(url)
        .split('?')
        .next()
        .unwrap_or(url)
        .to_lowercase();
    if path_only.ends_with(".pdf") {
        "pdf".to_string()
    } else if path_only.ends_with(".csv") {
        "csv".to_string()
    } else if path_only.ends_with(".tsv") {
        "tsv".to_string()
    } else if path_only.ends_with(".json") {
        "json".to_string()
    } else if path_only.ends_with(".xml") {
        "xml".to_string()
    } else if path_only.ends_with(".txt") || path_only.ends_with(".md") {
        "text".to_string()
    } else {
        "html".to_string()
    }
}

fn looks_like_block_or_unreadable_stub(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_lowercase();
    if trimmed.len() < 450 {
        let block_markers = [
            "access denied",
            "403 forbidden",
            "just a moment...",
            "checking your browser",
            "enable javascript and cookies",
            "please enable javascript",
            "request blocked",
            "attention required! | cloudflare",
            "you don't have permission to access",
            "not found",
        ];
        if block_markers.iter().any(|m| lower.contains(m)) {
            return true;
        }
    }
    false
}

fn count_markdown_table_rows(text: &str) -> Option<usize> {
    let mut total_data_rows = 0usize;
    let mut in_table = false;
    let mut saw_separator = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('|') && t.ends_with('|') && t.matches('|').count() >= 3 {
            let inner = t.trim_matches('|').trim();
            let is_sep = !inner.is_empty()
                && inner
                    .chars()
                    .all(|c| c == '-' || c == ':' || c == '|' || c.is_whitespace());
            if !in_table {
                in_table = true;
                saw_separator = false;
            } else if is_sep {
                saw_separator = true;
            } else if saw_separator {
                total_data_rows += 1;
            }
        } else {
            in_table = false;
            saw_separator = false;
        }
    }
    if total_data_rows > 0 {
        Some(total_data_rows)
    } else {
        None
    }
}

fn count_csv_rows(text: &str) -> usize {
    let non_empty: Vec<&str> = text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    if non_empty.len() <= 1 {
        0
    } else {
        non_empty.len() - 1
    }
}

fn count_json_records(val: &serde_json::Value) -> Option<usize> {
    if let Some(arr) = val.as_array() {
        return Some(arr.len());
    }
    if let Some(obj) = val.as_object() {
        for key in [
            "suppliers",
            "vendors",
            "records",
            "rows",
            "entries",
            "items",
            "results",
            "data",
            "contracts",
            "awards",
        ] {
            if let Some(arr) = obj.get(key).and_then(|v| v.as_array()) {
                return Some(arr.len());
            }
        }
    }
    None
}

fn extract_html_text_and_links(html: &str, base_url: &str) -> (String, String, Option<usize>, Vec<(String, String)>) {
    let title = HTML_TITLE_RE
        .captures(html)
        .map(|c| decode_basic_html_entities(&HTML_TAG_RE.replace_all(&c[1], "")).trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "Retrieved Page".to_string());

    let mut links: Vec<(String, String)> = Vec::new();
    let mut seen_urls: HashSet<String> = HashSet::new();
    for cap in HTML_HREF_RE.captures_iter(html) {
        let raw_href = cap
            .get(1)
            .or_else(|| cap.get(2))
            .or_else(|| cap.get(3))
            .map(|m| m.as_str())
            .unwrap_or("");
        let anchor_raw = cap.get(4).map(|m| m.as_str()).unwrap_or("");
        let anchor_text = decode_basic_html_entities(&HTML_TAG_RE.replace_all(anchor_raw, " "))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(resolved) = resolve_relative_url(base_url, raw_href) {
            if seen_urls.insert(resolved.clone()) {
                links.push((resolved, anchor_text));
            }
        }
    }

    let mut html_table_rows = 0usize;
    for cap in HTML_TR_RE.captures_iter(html) {
        if HTML_TD_RE.is_match(&cap[1]) {
            html_table_rows += 1;
        }
    }

    let no_scripts = SCRIPT_STYLE_RE.replace_all(html, "\n");
    let with_breaks = no_scripts
        .replace("</p>", "\n")
        .replace("</div>", "\n")
        .replace("</tr>", "\n")
        .replace("</li>", "\n")
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</td>", " | ")
        .replace("</th>", " | ");
    let stripped = HTML_TAG_RE.replace_all(&with_breaks, " ");
    let decoded = decode_basic_html_entities(&stripped);
    let normalized_lines: Vec<String> = decoded
        .lines()
        .map(|l| WHITESPACE_RE.replace_all(l, " ").trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let text = MULTI_NEWLINE_RE
        .replace_all(&normalized_lines.join("\n"), "\n\n")
        .trim()
        .to_string();

    let records = if html_table_rows > 0 {
        Some(html_table_rows)
    } else {
        None
    };

    (title, text, records, links)
}

fn discover_official_alternate_candidates(
    primary_url: &str,
    primary_format: &str,
    discovered_links: &[(String, String)],
    prefer_structured_data: bool,
) -> Vec<(String, String)> {
    let mut scored: Vec<(i32, String, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(primary_url.to_string());

    // 1. Official links discovered directly on the page
    for (link_url, anchor_text) in discovered_links {
        if !seen.insert(link_url.clone()) {
            continue;
        }
        if !is_same_official_origin(primary_url, link_url) {
            continue;
        }
        let fmt = infer_format(link_url, None);
        let lower_url = link_url.to_lowercase();
        let lower_anchor = anchor_text.to_lowercase();

        let is_alt_hint = matches!(fmt.as_str(), "csv" | "json" | "xml" | "tsv" | "pdf" | "text")
            || lower_url.contains("html")
            || lower_url.contains("accessible")
            || lower_url.contains("attachment")
            || lower_url.contains("download")
            || lower_url.contains("export")
            || lower_url.contains("report")
            || lower_url.contains("data")
            || lower_anchor.contains("html")
            || lower_anchor.contains("accessible")
            || lower_anchor.contains("pdf")
            || lower_anchor.contains("csv")
            || lower_anchor.contains("json")
            || lower_anchor.contains("xml")
            || lower_anchor.contains("full report")
            || lower_anchor.contains("view online")
            || lower_anchor.contains("read online")
            || lower_anchor.contains("download");

        if !is_alt_hint {
            continue;
        }

        let mut score = 0i32;
        if prefer_structured_data {
            score += match fmt.as_str() {
                "csv" | "tsv" => 100,
                "json" => 95,
                "xml" => 85,
                "html" => 65,
                "pdf" => 55,
                "text" => 50,
                _ => 20,
            };
        } else {
            score += match fmt.as_str() {
                "html" => 95,
                "pdf" => 85,
                "csv" | "tsv" => 75,
                "json" => 70,
                "xml" => 65,
                "text" => 60,
                _ => 20,
            };
        }
        if fmt != primary_format {
            score += 15;
        }
        if lower_anchor.contains("accessible") || lower_anchor.contains("html") || lower_anchor.contains("full report") {
            score += 20;
        }
        if lower_anchor.contains("supplier") || lower_anchor.contains("procurement") || lower_anchor.contains("dataset") || lower_anchor.contains("data") {
            score += 20;
        }
        scored.push((score, fmt, link_url.clone()));
    }

    // 2. Derived official companion formats when primary URL is a direct PDF or data file
    if let Some((scheme, authority, path_and_query)) = parse_url_parts(primary_url) {
        let path_only = path_and_query.split('?').next().unwrap_or(&path_and_query);
        let lower_path = path_only.to_lowercase();
        if lower_path.ends_with(".pdf") {
            let stem = &path_only[..path_only.len() - 4];
            let companion_exts: &[(&str, &str, i32)] = if prefer_structured_data {
                &[
                    (".csv", "csv", 90),
                    (".json", "json", 85),
                    (".html", "html", 80),
                    (".xml", "xml", 70),
                ]
            } else {
                &[
                    (".html", "html", 90),
                    (".htm", "html", 75),
                    (".csv", "csv", 70),
                    (".json", "json", 65),
                ]
            };
            for (ext, fmt, base_score) in companion_exts {
                let cand = format!("{}://{}{}{}", scheme, authority, stem, ext);
                if seen.insert(cand.clone()) {
                    scored.push((*base_score, fmt.to_string(), cand));
                }
            }
            // Parent publication directory page
            if let Some(slash_idx) = path_only.rfind('/') {
                if slash_idx > 1 {
                    let parent = format!("{}://{}{}", scheme, authority, &path_only[..slash_idx]);
                    if seen.insert(parent.clone()) {
                        scored.push((68, "html".to_string(), parent));
                    }
                }
            }
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored
        .into_iter()
        .take(MAX_ALTERNATE_FORMAT_CANDIDATES)
        .map(|(_, fmt, url)| (fmt, url))
        .collect()
}

fn try_local_pdf_extract(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    // 1. Try pdftotext if installed on host
    if let Ok(mut child) = std::process::Command::new("pdftotext")
        .args(["-", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        use std::io::Write;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(bytes);
        }
        if let Ok(output) = child.wait_with_output() {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if text.len() >= 20 {
                    return Some(text);
                }
            }
        }
    }

    // 2. Pure-Rust fallback for uncompressed PDF literal text strings inside BT...ET blocks
    let latin1: String = bytes.iter().map(|&b| b as char).collect();
    if !latin1.starts_with("%PDF-") {
        return None;
    }
    let mut extracted_parts: Vec<String> = Vec::new();
    for cap in PDF_TEXT_PAREN_RE.captures_iter(&latin1) {
        let s = cap[1].trim();
        let printable_ratio = s
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || ",.;:-/$%()".contains(*c))
            .count() as f32
            / s.len().max(1) as f32;
        if printable_ratio >= 0.85 && s.chars().any(|c| c.is_ascii_alphabetic()) {
            extracted_parts.push(s.to_string());
        }
    }
    let joined = extracted_parts.join(" ").trim().to_string();
    if joined.len() >= 24 {
        Some(joined)
    } else {
        None
    }
}

struct DirectFetchOutcome {
    attempt: RetrievalAttemptLog,
    result: Option<ResearchResult>,
    discovered_links: Vec<(String, String)>,
}

async fn direct_http_fetch_and_extract(
    client: &Client,
    target_url: &str,
    is_alternate: bool,
    max_chars: usize,
) -> DirectFetchOutcome {
    let mut format = infer_format(target_url, None);
    let resp = match client
        .get(target_url)
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/pdf,text/csv,application/json,application/xml;q=0.9,*/*;q=0.8",
        )
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return DirectFetchOutcome {
                attempt: RetrievalAttemptLog {
                    format,
                    url: target_url.to_string(),
                    provider: "direct-http".to_string(),
                    is_alternate_format: is_alternate,
                    request_attempted: true,
                    source_loaded: false,
                    extraction_succeeded: false,
                    http_status: None,
                    content_type: None,
                    bytes_loaded: 0,
                    extracted_chars: 0,
                    extracted_records: None,
                    error: Some(format!("HTTP request failed: {}", e)),
                },
                result: None,
                discovered_links: vec![],
            };
        }
    };

    let status_code = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .map(|s| s.to_string());
    format = infer_format(target_url, content_type.as_deref());

    let bytes = match resp.bytes().await {
        Ok(b) => b,
        Err(e) => {
            return DirectFetchOutcome {
                attempt: RetrievalAttemptLog {
                    format,
                    url: target_url.to_string(),
                    provider: "direct-http".to_string(),
                    is_alternate_format: is_alternate,
                    request_attempted: true,
                    source_loaded: false,
                    extraction_succeeded: false,
                    http_status: Some(status_code),
                    content_type,
                    bytes_loaded: 0,
                    extracted_chars: 0,
                    extracted_records: None,
                    error: Some(format!("Failed reading response body: {}", e)),
                },
                result: None,
                discovered_links: vec![],
            };
        }
    };

    let bytes_loaded = bytes.len();
    if !(200..300).contains(&status_code) {
        return DirectFetchOutcome {
            attempt: RetrievalAttemptLog {
                format,
                url: target_url.to_string(),
                provider: "direct-http".to_string(),
                is_alternate_format: is_alternate,
                request_attempted: true,
                source_loaded: false,
                extraction_succeeded: false,
                http_status: Some(status_code),
                content_type,
                bytes_loaded,
                extracted_chars: 0,
                extracted_records: None,
                error: Some(format!("HTTP status {}", status_code)),
            },
            result: None,
            discovered_links: vec![],
        };
    }

    if bytes_loaded == 0 {
        return DirectFetchOutcome {
            attempt: RetrievalAttemptLog {
                format,
                url: target_url.to_string(),
                provider: "direct-http".to_string(),
                is_alternate_format: is_alternate,
                request_attempted: true,
                source_loaded: false,
                extraction_succeeded: false,
                http_status: Some(status_code),
                content_type,
                bytes_loaded: 0,
                extracted_chars: 0,
                extracted_records: None,
                error: Some("Empty response body".to_string()),
            },
            result: None,
            discovered_links: vec![],
        };
    }

    // Detect PDF by magic bytes even if Content-Type was generic octet-stream
    if bytes.starts_with(b"%PDF-") {
        format = "pdf".to_string();
    }

    let mut discovered_links: Vec<(String, String)> = Vec::new();
    let (title, extracted_text, extracted_records, extract_err): (
        String,
        String,
        Option<usize>,
        Option<String>,
    ) = match format.as_str() {
        "pdf" => match try_local_pdf_extract(&bytes) {
            Some(txt) => ("PDF Document".to_string(), txt, None, None),
            None => (
                "PDF Document".to_string(),
                String::new(),
                None,
                Some("PDF loaded over HTTP but text could not be extracted locally (compressed/scanned PDF)".to_string()),
            ),
        },
        "csv" | "tsv" => {
            let text = String::from_utf8_lossy(&bytes).trim().to_string();
            let rows = count_csv_rows(&text);
            (
                format!("Official {} Dataset", format.to_uppercase()),
                text,
                Some(rows),
                None,
            )
        }
        "json" => {
            let raw = String::from_utf8_lossy(&bytes).trim().to_string();
            match serde_json::from_str::<serde_json::Value>(&raw) {
                Ok(val) => {
                    let count = count_json_records(&val);
                    let pretty = serde_json::to_string_pretty(&val).unwrap_or(raw);
                    ("Official JSON Data".to_string(), pretty, count, None)
                }
                Err(e) => (
                    "Official JSON Data".to_string(),
                    String::new(),
                    None,
                    Some(format!("Invalid JSON payload: {}", e)),
                ),
            }
        }
        "xml" => {
            let raw = String::from_utf8_lossy(&bytes).to_string();
            let text = HTML_TAG_RE.replace_all(&raw, " ");
            let cleaned = WHITESPACE_RE.replace_all(&text, " ").trim().to_string();
            ("Official XML Document".to_string(), cleaned, None, None)
        }
        "text" => {
            let text = String::from_utf8_lossy(&bytes).trim().to_string();
            ("Official Text Document".to_string(), text, None, None)
        }
        _ => {
            let html = String::from_utf8_lossy(&bytes).to_string();
            let (t, txt, rows, links) = extract_html_text_and_links(&html, target_url);
            discovered_links = links;
            (t, txt, rows, None)
        }
    };

    let blocked_stub = looks_like_block_or_unreadable_stub(&extracted_text);
    let extracted_chars = extracted_text.chars().count();
    let extraction_succeeded = extract_err.is_none() && !blocked_stub && extracted_chars >= 20;

    let err_msg = if let Some(e) = extract_err {
        Some(e)
    } else if blocked_stub {
        Some("Source returned access-denied, anti-bot, or unreadable stub content".to_string())
    } else if extracted_chars < 20 {
        Some("Extracted text was empty or too short".to_string())
    } else {
        None
    };

    let result = if extraction_succeeded {
        Some(ResearchResult {
            source: format!("direct-http-{}", format),
            title,
            summary: truncate_clean(&extracted_text, max_chars),
            url: target_url.to_string(),
            relevance_score: if is_alternate { 0.96 } else { 1.0 },
        })
    } else {
        None
    };

    DirectFetchOutcome {
        attempt: RetrievalAttemptLog {
            format,
            url: target_url.to_string(),
            provider: "direct-http".to_string(),
            is_alternate_format: is_alternate,
            request_attempted: true,
            source_loaded: true,
            extraction_succeeded,
            http_status: Some(status_code),
            content_type,
            bytes_loaded,
            extracted_chars,
            extracted_records,
            error: err_msg,
        },
        result,
        discovered_links,
    }
}

struct FirecrawlScrapeOutcome {
    attempt: RetrievalAttemptLog,
    result: Option<ResearchResult>,
    discovered_links: Vec<(String, String)>,
}

async fn scrape_firecrawl_detailed(
    client: &Client,
    target_url: &str,
    api_key: &str,
    is_alternate: bool,
    max_chars: usize,
) -> FirecrawlScrapeOutcome {
    let api_endpoint = "https://api.firecrawl.dev/v1/scrape";
    let format = infer_format(target_url, None);
    let payload = serde_json::json!({
        "url": target_url,
        "formats": ["markdown", "links"]
    });

    info!("Querying Firecrawl Scrape API for: '{}'...", target_url);

    let resp = match client
        .post(api_endpoint)
        .header("Authorization", format!("Bearer {}", api_key.trim()))
        .header("Content-Type", "application/json")
        .json(&payload)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return FirecrawlScrapeOutcome {
                attempt: RetrievalAttemptLog {
                    format,
                    url: target_url.to_string(),
                    provider: "firecrawl-scrape".to_string(),
                    is_alternate_format: is_alternate,
                    request_attempted: true,
                    source_loaded: false,
                    extraction_succeeded: false,
                    http_status: None,
                    content_type: None,
                    bytes_loaded: 0,
                    extracted_chars: 0,
                    extracted_records: None,
                    error: Some(format!("Firecrawl HTTP request failed: {}", e)),
                },
                result: None,
                discovered_links: vec![],
            };
        }
    };

    let api_status = resp.status().as_u16();
    if !resp.status().is_success() {
        let err_text = resp.text().await.unwrap_or_default();
        return FirecrawlScrapeOutcome {
            attempt: RetrievalAttemptLog {
                format,
                url: target_url.to_string(),
                provider: "firecrawl-scrape".to_string(),
                is_alternate_format: is_alternate,
                request_attempted: true,
                source_loaded: false,
                extraction_succeeded: false,
                http_status: Some(api_status),
                content_type: None,
                bytes_loaded: err_text.len(),
                extracted_chars: 0,
                extracted_records: None,
                error: Some(format!("Firecrawl Scrape API error ({}): {}", api_status, truncate_clean(&err_text, 240))),
            },
            result: None,
            discovered_links: vec![],
        };
    }

    let json: serde_json::Value = match resp.json().await {
        Ok(j) => j,
        Err(e) => {
            return FirecrawlScrapeOutcome {
                attempt: RetrievalAttemptLog {
                    format,
                    url: target_url.to_string(),
                    provider: "firecrawl-scrape".to_string(),
                    is_alternate_format: is_alternate,
                    request_attempted: true,
                    source_loaded: false,
                    extraction_succeeded: false,
                    http_status: Some(api_status),
                    content_type: None,
                    bytes_loaded: 0,
                    extracted_chars: 0,
                    extracted_records: None,
                    error: Some(format!("Failed to parse Firecrawl JSON: {}", e)),
                },
                result: None,
                discovered_links: vec![],
            };
        }
    };

    let data = match json.get("data") {
        Some(d) => d,
        None => {
            return FirecrawlScrapeOutcome {
                attempt: RetrievalAttemptLog {
                    format,
                    url: target_url.to_string(),
                    provider: "firecrawl-scrape".to_string(),
                    is_alternate_format: is_alternate,
                    request_attempted: true,
                    source_loaded: false,
                    extraction_succeeded: false,
                    http_status: Some(api_status),
                    content_type: None,
                    bytes_loaded: 0,
                    extracted_chars: 0,
                    extracted_records: None,
                    error: Some("No 'data' object found in Firecrawl response".to_string()),
                },
                result: None,
                discovered_links: vec![],
            };
        }
    };

    let markdown = data.get("markdown").and_then(|v| v.as_str()).unwrap_or("");
    let metadata = data.get("metadata");
    let source_status = metadata
        .and_then(|m| m.get("statusCode"))
        .and_then(|v| v.as_u64())
        .map(|v| v as u16)
        .or(Some(200));
    let content_type = metadata
        .and_then(|m| m.get("contentType"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let title = metadata
        .and_then(|m| m.get("title"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Scraped Page");
    let source_url = metadata
        .and_then(|m| m.get("sourceURL"))
        .and_then(|v| v.as_str())
        .unwrap_or(target_url);

    let mut discovered_links: Vec<(String, String)> = Vec::new();
    if let Some(arr) = data.get("links").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(u) = item.as_str() {
                if let Some(resolved) = resolve_relative_url(source_url, u) {
                    discovered_links.push((resolved, String::new()));
                }
            }
        }
    }

    let resolved_format = infer_format(source_url, content_type.as_deref());
    let source_loaded = source_status.map(|s| (200..300).contains(&s)).unwrap_or(true);
    let blocked_stub = looks_like_block_or_unreadable_stub(markdown);
    let extracted_chars = markdown.trim().chars().count();
    let extracted_records = count_markdown_table_rows(markdown);
    let extraction_succeeded = source_loaded && !blocked_stub && extracted_chars >= 20;

    let error = if !source_loaded {
        Some(format!("Source returned HTTP {:?}", source_status))
    } else if blocked_stub {
        Some("Source returned access-denied, anti-bot, or unreadable stub content".to_string())
    } else if extracted_chars < 20 {
        Some("Firecrawl returned empty or minimal extracted text".to_string())
    } else {
        None
    };

    let result = if extraction_succeeded {
        Some(ResearchResult {
            source: "firecrawl-scrape".to_string(),
            title: title.to_string(),
            summary: truncate_clean(markdown.trim(), max_chars),
            url: source_url.to_string(),
            relevance_score: if is_alternate { 0.97 } else { 1.0 },
        })
    } else {
        None
    };

    FirecrawlScrapeOutcome {
        attempt: RetrievalAttemptLog {
            format: resolved_format,
            url: source_url.to_string(),
            provider: "firecrawl-scrape".to_string(),
            is_alternate_format: is_alternate,
            request_attempted: true,
            source_loaded,
            extraction_succeeded,
            http_status: source_status,
            content_type,
            bytes_loaded: markdown.len(),
            extracted_chars,
            extracted_records,
            error,
        },
        result,
        discovered_links,
    }
}

async fn search_firecrawl(
    client: &Client,
    query: &str,
    max_results: usize,
    api_key: &str,
) -> (Vec<ResearchResult>, RetrievalAttemptLog) {
    let mut results = Vec::new();
    let url = "https://api.firecrawl.dev/v1/search";

    let payload = serde_json::json!({
        "query": query,
        "limit": max_results,
    });

    info!("Querying Firecrawl Search API for: '{}'...", query);

    let res = client
        .post(url)
        .header("Authorization", format!("Bearer {}", api_key.trim()))
        .header("Content-Type", "application/json")
        .json(&payload)
        .send()
        .await;

    let mut http_status = None;
    let mut source_loaded = false;
    let mut err_msg = None;

    match res {
        Ok(resp) => {
            http_status = Some(resp.status().as_u16());
            if resp.status().is_success() {
                source_loaded = true;
                if let Ok(data) = resp.json::<serde_json::Value>().await {
                    if let Some(items) = data.get("data").and_then(|v| v.as_array()) {
                        for (i, item) in items.iter().enumerate() {
                            let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("Untitled");
                            let item_url = item.get("url").and_then(|v| v.as_str()).unwrap_or("");

                            let content = item
                                .get("markdown")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.trim().is_empty())
                                .or_else(|| item.get("description").and_then(|v| v.as_str()))
                                .unwrap_or("");

                            let summary = truncate_clean(content, 1600);
                            if !summary.is_empty() {
                                results.push(ResearchResult {
                                    source: "firecrawl".to_string(),
                                    title: title.to_string(),
                                    summary,
                                    url: item_url.to_string(),
                                    relevance_score: 0.98 - (i as f32 * 0.02),
                                });
                            }
                        }
                    }
                } else {
                    err_msg = Some("Failed to parse Firecrawl search JSON".to_string());
                }
            } else {
                warn!("Firecrawl API error status: {}", resp.status());
                err_msg = Some(format!("Firecrawl Search HTTP {}", resp.status()));
            }
        }
        Err(e) => {
            warn!("Firecrawl search request failed: {}", e);
            err_msg = Some(format!("Firecrawl search request failed: {}", e));
        }
    }

    let extracted_chars: usize = results.iter().map(|r| r.summary.chars().count()).sum();
    let attempt = RetrievalAttemptLog {
        format: "search".to_string(),
        url: url.to_string(),
        provider: "firecrawl-search".to_string(),
        is_alternate_format: false,
        request_attempted: true,
        source_loaded,
        extraction_succeeded: !results.is_empty(),
        http_status,
        content_type: Some("application/json".to_string()),
        bytes_loaded: extracted_chars,
        extracted_chars,
        extracted_records: Some(results.len()),
        error: err_msg,
    };
    (results, attempt)
}

async fn search_searxng(
    client: &Client,
    query: &str,
    max_results: usize,
    base_url: &str,
) -> (Vec<ResearchResult>, RetrievalAttemptLog) {
    let mut results = Vec::new();
    let clean_base = base_url.trim_end_matches('/');
    let search_url = format!("{}/search?q={}&format=json", clean_base, urlencoding::encode(query));

    info!("Querying SearXNG API for: '{}' at {}...", query, search_url);

    let res = client.get(&search_url).timeout(Duration::from_secs(4)).send().await;
    let mut http_status = None;
    let mut source_loaded = false;
    let mut err_msg = None;

    match res {
        Ok(resp) => {
            http_status = Some(resp.status().as_u16());
            if resp.status().is_success() {
                source_loaded = true;
                if let Ok(data) = resp.json::<serde_json::Value>().await {
                    if let Some(items) = data.get("results").and_then(|v| v.as_array()) {
                        for (i, item) in items.iter().enumerate() {
                            let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("Untitled");
                            let item_url = item.get("url").and_then(|v| v.as_str()).unwrap_or("");
                            let content = item.get("content").and_then(|v| v.as_str()).unwrap_or("");
                            let engine = item.get("engine").and_then(|v| v.as_str()).unwrap_or("searxng");

                            let summary = truncate_clean(content, 1200);
                            if !summary.is_empty() {
                                results.push(ResearchResult {
                                    source: format!("searxng ({})", engine),
                                    title: title.to_string(),
                                    summary,
                                    url: item_url.to_string(),
                                    relevance_score: 0.96 - (i as f32 * 0.02),
                                });
                            }
                            if results.len() >= max_results {
                                break;
                            }
                        }
                    }
                } else {
                    err_msg = Some("Failed to parse SearXNG JSON".to_string());
                }
            } else {
                warn!("SearXNG API error status: {}", resp.status());
                err_msg = Some(format!("SearXNG HTTP {}", resp.status()));
            }
        }
        Err(e) => {
            warn!("SearXNG API connection failed: {}", e);
            err_msg = Some(format!("SearXNG unreachable: {}", e));
        }
    }

    let extracted_chars: usize = results.iter().map(|r| r.summary.chars().count()).sum();
    let attempt = RetrievalAttemptLog {
        format: "search".to_string(),
        url: search_url,
        provider: "searxng".to_string(),
        is_alternate_format: false,
        request_attempted: true,
        source_loaded,
        extraction_succeeded: !results.is_empty(),
        http_status,
        content_type: Some("application/json".to_string()),
        bytes_loaded: extracted_chars,
        extracted_chars,
        extracted_records: Some(results.len()),
        error: err_msg,
    };
    (results, attempt)
}

async fn search_wikipedia(
    client: &Client,
    query: &str,
    max_results: usize,
) -> (Vec<ResearchResult>, RetrievalAttemptLog) {
    let key_terms = extract_key_terms(query);
    let mut results = Vec::new();
    let mut seen_titles = HashSet::new();
    let mut source_loaded = false;

    let open_url = format!(
        "https://en.wikipedia.org/w/api.php?action=opensearch&search={}&limit=3&format=json",
        urlencoding::encode(&key_terms)
    );
    if let Ok(resp) = client.get(&open_url).send().await {
        if resp.status().is_success() {
            source_loaded = true;
            if let Ok(data) = resp.json::<serde_json::Value>().await {
                if let Some(titles) = data.get(1).and_then(|v| v.as_array()) {
                    for t in titles.iter().filter_map(|v| v.as_str()) {
                        seen_titles.insert(t.to_string());
                    }
                }
            }
        }
    }

    let search_url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srlimit={}&format=json",
        urlencoding::encode(&key_terms),
        max_results
    );
    if let Ok(resp) = client.get(&search_url).send().await {
        if resp.status().is_success() {
            source_loaded = true;
            if let Ok(data) = resp.json::<serde_json::Value>().await {
                if let Some(search_results) = data
                    .get("query")
                    .and_then(|q| q.get("search"))
                    .and_then(|s| s.as_array())
                {
                    for r in search_results {
                        if let Some(t) = r.get("title").and_then(|v| v.as_str()) {
                            seen_titles.insert(t.to_string());
                        }
                    }
                }
            }
        }
    }

    let titles: Vec<String> = seen_titles.into_iter().take(max_results).collect();
    if !titles.is_empty() {
        let titles_joined = titles.join("|");
        let extract_url = format!(
            "https://en.wikipedia.org/w/api.php?action=query&prop=extracts&exintro&explaintext&exlimit={}&titles={}&format=json",
            max_results,
            urlencoding::encode(&titles_joined)
        );
        if let Ok(resp) = client.get(&extract_url).send().await {
            if let Ok(data) = resp.json::<serde_json::Value>().await {
                if let Some(pages) = data
                    .get("query")
                    .and_then(|q| q.get("pages"))
                    .and_then(|p| p.as_object())
                {
                    for (i, page) in pages.values().enumerate() {
                        let title = page.get("title").and_then(|v| v.as_str()).unwrap_or("Unknown");
                        let extract = page.get("extract").and_then(|v| v.as_str()).unwrap_or("");
                        if extract.len() < 40 {
                            continue;
                        }
                        results.push(ResearchResult {
                            source: "wikipedia".to_string(),
                            title: title.to_string(),
                            summary: truncate_clean(extract, 800),
                            url: format!("https://en.wikipedia.org/wiki/{}", title.replace(' ', "_")),
                            relevance_score: 0.92 - (i as f32 * 0.04),
                        });
                    }
                }
            }
        }
    }

    let extracted_chars: usize = results.iter().map(|r| r.summary.chars().count()).sum();
    let attempt = RetrievalAttemptLog {
        format: "search".to_string(),
        url: search_url,
        provider: "wikipedia".to_string(),
        is_alternate_format: false,
        request_attempted: true,
        source_loaded,
        extraction_succeeded: !results.is_empty(),
        http_status: if source_loaded { Some(200) } else { None },
        content_type: Some("application/json".to_string()),
        bytes_loaded: extracted_chars,
        extracted_chars,
        extracted_records: Some(results.len()),
        error: None,
    };
    (results, attempt)
}

async fn search_arxiv(
    client: &Client,
    query: &str,
    max_results: usize,
) -> (Vec<ResearchResult>, RetrievalAttemptLog) {
    let mut results = Vec::new();
    let search_query = query.replace(' ', "+");
    let url = format!(
        "http://export.arxiv.org/api/query?search_query=all:{}&start=0&max_results={}",
        urlencoding::encode(&search_query),
        max_results
    );

    if max_results == 0 {
        return (
            results,
            RetrievalAttemptLog {
                format: "search".to_string(),
                url,
                provider: "arxiv".to_string(),
                is_alternate_format: false,
                request_attempted: false,
                source_loaded: false,
                extraction_succeeded: false,
                http_status: None,
                content_type: None,
                bytes_loaded: 0,
                extracted_chars: 0,
                extracted_records: Some(0),
                error: None,
            },
        );
    }

    let mut source_loaded = false;
    let mut http_status = None;
    let mut err_msg = None;

    match client.get(&url).send().await {
        Ok(resp) => {
            http_status = Some(resp.status().as_u16());
            if resp.status().is_success() {
                source_loaded = true;
                if let Ok(text) = resp.text().await {
                    let re_entry = Regex::new(r"(?s)<entry>(.*?)</entry>").unwrap();
                    let re_title = Regex::new(r"(?s)<title>(.*?)</title>").unwrap();
                    let re_summary = Regex::new(r"(?s)<summary>(.*?)</summary>").unwrap();
                    let re_id = Regex::new(r"(?s)<id>(.*?)</id>").unwrap();

                    for cap in re_entry.captures_iter(&text) {
                        let entry_content = &cap[1];
                        let title = re_title
                            .captures(entry_content)
                            .map(|c| c[1].to_string())
                            .unwrap_or_default();
                        let summary = re_summary
                            .captures(entry_content)
                            .map(|c| c[1].to_string())
                            .unwrap_or_default();
                        let id = re_id
                            .captures(entry_content)
                            .map(|c| c[1].to_string())
                            .unwrap_or_default();

                        results.push(ResearchResult {
                            source: "arxiv".to_string(),
                            title: title.replace('\n', " ").trim().to_string(),
                            summary: summary.replace('\n', " ").trim().chars().take(500).collect(),
                            url: id.trim().to_string(),
                            relevance_score: 0.78,
                        });
                        if results.len() >= max_results {
                            break;
                        }
                    }
                }
            } else {
                err_msg = Some(format!("arXiv HTTP {}", resp.status()));
            }
        }
        Err(e) => {
            err_msg = Some(format!("arXiv request failed: {}", e));
        }
    }

    let extracted_chars: usize = results.iter().map(|r| r.summary.chars().count()).sum();
    let attempt = RetrievalAttemptLog {
        format: "search".to_string(),
        url,
        provider: "arxiv".to_string(),
        is_alternate_format: false,
        request_attempted: true,
        source_loaded,
        extraction_succeeded: !results.is_empty(),
        http_status,
        content_type: Some("application/atom+xml".to_string()),
        bytes_loaded: extracted_chars,
        extracted_chars,
        extracted_records: Some(results.len()),
        error: err_msg,
    };
    (results, attempt)
}

fn build_http_client() -> Client {
    Client::builder()
        .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36 NefertitiHive/2.2")
        .timeout(Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::limited(6))
        .build()
        .unwrap()
}

pub async fn execute_scrape_pipeline(
    client: &Client,
    payload: &ScrapeRequest,
    firecrawl_key: &str,
    allow_local: bool,
) -> ScrapeResponse {
    let max_chars = payload.max_chars.unwrap_or(DEFAULT_SCRAPE_MAX_CHARS).clamp(1000, 60_000);
    let has_firecrawl = !firecrawl_key.trim().is_empty();

    let mut browsing_backends = Vec::new();
    if has_firecrawl {
        browsing_backends.push("firecrawl".to_string());
    }
    browsing_backends.push("direct-http".to_string());
    let browsing_available = !browsing_backends.is_empty();

    if let Err(reason) = is_url_allowed(&payload.url, allow_local) {
        let diag = RetrievalDiagnostics {
            browsing_available,
            browsing_backends,
            request_attempted: false,
            source_loaded: false,
            extraction_succeeded: false,
            failure_stage: Some("request_blocked".to_string()),
            failure_reason: Some(reason.clone()),
            selected_format: None,
            selected_url: None,
            alternate_formats_tried: vec![],
            attempts: vec![],
            expected_records: payload.expected_records,
            verified_records_count: payload.expected_records.map(|_| 0),
            missing_records_count: payload.expected_records,
            partial_results_available: false,
        };
        warn!(
            "RETRIEVAL_DIAGNOSTIC url={} browsing_available={} request_attempted=false source_loaded=false extraction_succeeded=false failure_stage=request_blocked reason={}",
            payload.url, diag.browsing_available, reason
        );
        return ScrapeResponse {
            success: false,
            result: None,
            partial_result: None,
            error: Some(reason),
            diagnostics: diag,
        };
    }

    let primary_format = infer_format(&payload.url, None);
    let mut attempts: Vec<RetrievalAttemptLog> = Vec::new();
    let mut alternate_formats_tried: Vec<RetrievalAttemptLog> = Vec::new();
    let mut all_discovered_links: Vec<(String, String)> = Vec::new();

    struct BestCandidate {
        result: Option<ResearchResult>,
        records: Option<usize>,
        chars: usize,
        format: Option<String>,
    }

    impl BestCandidate {
        fn consider(
            &mut self,
            expected_records: Option<usize>,
            attempt: &RetrievalAttemptLog,
            res: Option<ResearchResult>,
        ) {
            if let Some(r) = res {
                let rec_score = attempt.extracted_records.unwrap_or(0);
                let best_rec_score = self.records.unwrap_or(0);
                let is_better = self.result.is_none()
                    || (expected_records.is_some() && rec_score > best_rec_score)
                    || (rec_score == best_rec_score && attempt.extracted_chars > self.chars);
                if is_better {
                    self.result = Some(r);
                    self.records = attempt.extracted_records;
                    self.chars = attempt.extracted_chars;
                    self.format = Some(attempt.format.clone());
                }
            }
        }
    }

    let mut best = BestCandidate {
        result: None,
        records: None,
        chars: 0,
        format: None,
    };

    // 1. Primary attempt via Firecrawl (when configured and URL is public)
    if has_firecrawl && !allow_local {
        let fc = scrape_firecrawl_detailed(client, &payload.url, firecrawl_key, false, max_chars).await;
        all_discovered_links.extend(fc.discovered_links);
        best.consider(payload.expected_records, &fc.attempt, fc.result);
        attempts.push(fc.attempt);
    }

    // 2. Direct HTTP fallback (if Firecrawl was skipped, failed, or returned thin/insufficient records)
    let need_direct_primary = best.result.is_none()
        || best.chars < MIN_SUBSTANTIVE_CHARS
        || payload
            .expected_records
            .map(|exp| best.records.unwrap_or(0) < exp)
            .unwrap_or(false);

    if need_direct_primary {
        let direct = direct_http_fetch_and_extract(client, &payload.url, false, max_chars).await;
        all_discovered_links.extend(direct.discovered_links);
        best.consider(payload.expected_records, &direct.attempt, direct.result);
        attempts.push(direct.attempt);
    }

    // 3. Official alternate format recovery when primary failed, returned thin landing metadata,
    //    or returned fewer records than expected
    let records_incomplete = payload
        .expected_records
        .map(|exp| best.records.unwrap_or(0) < exp)
        .unwrap_or(false);
    let primary_is_landing_with_official_links = primary_format == "html"
        && !all_discovered_links.is_empty()
        && (best.chars < 1200 || records_incomplete);

    let should_try_alternates = payload.try_alternate_formats
        && (best.result.is_none() || records_incomplete || primary_is_landing_with_official_links);

    if should_try_alternates {
        let mut alt_candidates = discover_official_alternate_candidates(
            &payload.url,
            &primary_format,
            &all_discovered_links,
            payload.expected_records.is_some(),
        );

        // If primary was a direct PDF and Firecrawl is available (non-local), also search same official host
        if primary_format == "pdf" && has_firecrawl && !allow_local && alt_candidates.len() < MAX_ALTERNATE_FORMAT_CANDIDATES {
            if let Some((_, authority, path_q)) = parse_url_parts(&payload.url) {
                let host = host_without_port(&authority);
                let stem = path_q
                    .split('?')
                    .next()
                    .unwrap_or("")
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches(".pdf")
                    .replace(['-', '_'], " ");
                if !stem.trim().is_empty() {
                    let site_query = format!("site:{} {}", host, stem.trim());
                    let (sr, _) = search_firecrawl(client, &site_query, 3, firecrawl_key).await;
                    for item in sr {
                        if item.url != payload.url
                            && is_same_official_origin(&payload.url, &item.url)
                            && !alt_candidates.iter().any(|(_, u)| u == &item.url)
                        {
                            alt_candidates.push((infer_format(&item.url, None), item.url));
                            if alt_candidates.len() >= MAX_ALTERNATE_FORMAT_CANDIDATES {
                                break;
                            }
                        }
                    }
                }
            }
        }

        for (_cand_fmt, cand_url) in alt_candidates {
            if is_url_allowed(&cand_url, allow_local).is_err() {
                continue;
            }
            // Prefer direct HTTP for structured data / local tests, Firecrawl for public PDFs/HTML when direct fails
            let direct = direct_http_fetch_and_extract(client, &cand_url, true, max_chars).await;
            let mut chosen_attempt = direct.attempt;
            let mut chosen_result = direct.result;

            if !chosen_attempt.extraction_succeeded && has_firecrawl && !allow_local {
                let fc = scrape_firecrawl_detailed(client, &cand_url, firecrawl_key, true, max_chars).await;
                if fc.attempt.extraction_succeeded || !chosen_attempt.source_loaded {
                    chosen_attempt = fc.attempt;
                    chosen_result = fc.result;
                }
            }

            best.consider(payload.expected_records, &chosen_attempt, chosen_result);
            alternate_formats_tried.push(chosen_attempt.clone());
            attempts.push(chosen_attempt);

            // Stop early if we got substantive content AND satisfied expected_records (if any)
            let satisfied = best.result.is_some()
                && best.chars >= MIN_SUBSTANTIVE_CHARS
                && payload
                    .expected_records
                    .map(|exp| best.records.unwrap_or(0) >= exp)
                    .unwrap_or(true);
            if satisfied {
                break;
            }
        }
    }

    let best_result = best.result;
    let best_records = best.records;
    let best_chars = best.chars;
    let best_format = best.format;

    let request_attempted = attempts.iter().any(|a| a.request_attempted);
    let source_loaded = attempts.iter().any(|a| a.source_loaded);
    let extraction_succeeded = best_result.is_some();

    let (verified_records_count, missing_records_count) = match payload.expected_records {
        Some(expected) => {
            let verified = best_records.unwrap_or(0);
            (Some(verified), Some(expected.saturating_sub(verified)))
        }
        None => (best_records, None),
    };

    let records_shortfall = match (payload.expected_records, verified_records_count) {
        (Some(exp), Some(ver)) => ver < exp,
        _ => false,
    };

    let failure_stage = if !browsing_available {
        Some("browsing_unavailable".to_string())
    } else if !request_attempted {
        Some("request_not_attempted".to_string())
    } else if !source_loaded {
        Some("source_load_failed".to_string())
    } else if !extraction_succeeded {
        Some("extraction_failed".to_string())
    } else if records_shortfall {
        Some("partial_records".to_string())
    } else {
        None
    };

    let failure_reason = if let Some(ref stage) = failure_stage {
        if stage == "partial_records" {
            Some(format!(
                "Verified {} of {} expected records ({} missing)",
                verified_records_count.unwrap_or(0),
                payload.expected_records.unwrap_or(0),
                missing_records_count.unwrap_or(0)
            ))
        } else {
            attempts
                .iter()
                .filter_map(|a| a.error.as_ref())
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .take(3)
                .collect::<Vec<_>>()
                .join("; ")
                .into()
        }
    } else {
        None
    };

    let partial_results_available = best_result.is_some() && (records_shortfall || best_chars > 0);
    let selected_url = best_result.as_ref().map(|r| r.url.clone());

    let diagnostics = RetrievalDiagnostics {
        browsing_available,
        browsing_backends,
        request_attempted,
        source_loaded,
        extraction_succeeded,
        failure_stage: failure_stage.clone(),
        failure_reason: failure_reason.clone(),
        selected_format: best_format,
        selected_url,
        alternate_formats_tried,
        attempts,
        expected_records: payload.expected_records,
        verified_records_count,
        missing_records_count,
        partial_results_available,
    };

    info!(
        "RETRIEVAL_DIAGNOSTIC url={} browsing_available={} request_attempted={} source_loaded={} extraction_succeeded={} alt_formats_tried={} expected_records={:?} verified_records={:?} missing_records={:?} failure_stage={:?}",
        payload.url,
        diagnostics.browsing_available,
        diagnostics.request_attempted,
        diagnostics.source_loaded,
        diagnostics.extraction_succeeded,
        diagnostics.alternate_formats_tried.len(),
        diagnostics.expected_records,
        diagnostics.verified_records_count,
        diagnostics.missing_records_count,
        diagnostics.failure_stage
    );

    let (success, result_out, partial_out, err_out) = if extraction_succeeded && !records_shortfall {
        (true, best_result, None, None)
    } else if extraction_succeeded && records_shortfall {
        // Return verified partial result cleanly while signaling shortfall in diagnostics
        (true, best_result.clone(), best_result, failure_reason)
    } else {
        (false, None, None, failure_reason.or_else(|| Some("Could not load or extract target source".to_string())))
    };

    ScrapeResponse {
        success,
        result: result_out,
        partial_result: partial_out,
        error: err_out,
        diagnostics,
    }
}

async fn handle_research(Json(payload): Json<ResearchRequest>) -> Json<ResearchResponse> {
    let start = Instant::now();
    let client = build_http_client();

    let mut all_results = Vec::new();
    let is_deep = payload.tier.unwrap_or(2.0) >= 2.5;
    let wiki_count = if is_deep { 5 } else { 3 };
    let arxiv_count = if is_deep { 3 } else { 0 };
    let fc_count = if is_deep { 5 } else { 3 };
    let sx_count = if is_deep { 5 } else { 3 };

    let firecrawl_key = std::env::var("FIRECRAWL_API_KEY").unwrap_or_default();
    let has_firecrawl = !firecrawl_key.trim().is_empty();

    let searxng_url = std::env::var("SEARXNG_URL").unwrap_or_default();
    let has_searxng = !searxng_url.trim().is_empty();

    let mut browsing_backends = vec!["wikipedia".to_string(), "arxiv".to_string()];
    if has_firecrawl {
        browsing_backends.insert(0, "firecrawl".to_string());
    }
    if has_searxng {
        browsing_backends.push("searxng".to_string());
    }

    let (fc_out, sx_out, wiki_out, arxiv_out) = tokio::join!(
        async {
            if has_firecrawl {
                Some(search_firecrawl(&client, &payload.query, fc_count, &firecrawl_key).await)
            } else {
                None
            }
        },
        async {
            if has_searxng {
                Some(search_searxng(&client, &payload.query, sx_count, &searxng_url).await)
            } else {
                None
            }
        },
        search_wikipedia(&client, &payload.query, wiki_count),
        search_arxiv(&client, &payload.query, arxiv_count)
    );

    let mut attempts = Vec::new();
    if let Some((res, att)) = fc_out {
        all_results.extend(res);
        attempts.push(att);
    }
    if let Some((res, att)) = sx_out {
        all_results.extend(res);
        attempts.push(att);
    }
    all_results.extend(wiki_out.0);
    attempts.push(wiki_out.1);
    all_results.extend(arxiv_out.0);
    if arxiv_out.1.request_attempted {
        attempts.push(arxiv_out.1);
    }

    all_results.sort_by(|a, b| {
        b.relevance_score
            .partial_cmp(&a.relevance_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let total = all_results.len();
    let request_attempted = attempts.iter().any(|a| a.request_attempted);
    let source_loaded = attempts.iter().any(|a| a.source_loaded);
    let extraction_succeeded = total > 0;
    let verified_records = payload.expected_records.map(|_| total);
    let missing_records = payload.expected_records.map(|exp| exp.saturating_sub(total));
    let failure_stage = if !source_loaded {
        Some("source_load_failed".to_string())
    } else if !extraction_succeeded {
        Some("extraction_failed".to_string())
    } else if missing_records.unwrap_or(0) > 0 {
        Some("partial_records".to_string())
    } else {
        None
    };

    let diagnostics = RetrievalDiagnostics {
        browsing_available: !browsing_backends.is_empty(),
        browsing_backends,
        request_attempted,
        source_loaded,
        extraction_succeeded,
        failure_stage: failure_stage.clone(),
        failure_reason: if total == 0 {
            Some(format!("All search providers returned 0 results for '{}'", payload.query))
        } else if missing_records.unwrap_or(0) > 0 {
            Some(format!(
                "Verified {} of {} expected entries ({} missing)",
                total,
                payload.expected_records.unwrap_or(0),
                missing_records.unwrap_or(0)
            ))
        } else {
            None
        },
        selected_format: if total > 0 { Some("search".to_string()) } else { None },
        selected_url: all_results.first().map(|r| r.url.clone()),
        alternate_formats_tried: vec![],
        attempts,
        expected_records: payload.expected_records,
        verified_records_count: verified_records,
        missing_records_count: missing_records,
        partial_results_available: total > 0,
    };

    info!(
        "RETRIEVAL_DIAGNOSTIC query='{}' browsing_available={} request_attempted={} source_loaded={} extraction_succeeded={} total_results={} expected_records={:?} missing_records={:?} failure_stage={:?}",
        payload.query,
        diagnostics.browsing_available,
        diagnostics.request_attempted,
        diagnostics.source_loaded,
        diagnostics.extraction_succeeded,
        total,
        diagnostics.expected_records,
        diagnostics.missing_records_count,
        diagnostics.failure_stage
    );

    Json(ResearchResponse {
        query: payload.query,
        results: all_results.into_iter().take(payload.max_results).collect(),
        total_results: total,
        search_time: start.elapsed().as_secs_f32(),
        diagnostics,
    })
}

async fn handle_scrape(Json(payload): Json<ScrapeRequest>) -> Json<ScrapeResponse> {
    let client = build_http_client();
    let firecrawl_key = std::env::var("FIRECRAWL_API_KEY").unwrap_or_default();
    let allow_local = std::env::var("RESEARCH_ALLOW_LOCAL_URLS")
        .map(|v| matches!(v.trim().to_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false);
    let resp = execute_scrape_pipeline(&client, &payload, &firecrawl_key, allow_local).await;
    Json(resp)
}

async fn handle_health() -> Json<serde_json::Value> {
    let firecrawl_configured = !std::env::var("FIRECRAWL_API_KEY")
        .unwrap_or_default()
        .trim()
        .is_empty();
    let searxng_url = std::env::var("SEARXNG_URL").unwrap_or_default();
    let searxng_configured = !searxng_url.trim().is_empty();
    let searxng_reachable = if searxng_configured {
        let probe_url = format!("{}/healthz", searxng_url.trim_end_matches('/'));
        match Client::builder().timeout(Duration::from_millis(1200)).build() {
            Ok(probe_client) => probe_client
                .get(&probe_url)
                .send()
                .await
                .map(|r| r.status().as_u16() < 500)
                .unwrap_or(false),
            Err(_) => false,
        }
    } else {
        false
    };

    let mut backends = vec!["direct-http"];
    if firecrawl_configured {
        backends.insert(0, "firecrawl");
    }
    if searxng_reachable {
        backends.push("searxng");
    }

    Json(serde_json::json!({
        "status": "healthy",
        "browsing_available": true,
        "browsing_backends": backends,
        "firecrawl_configured": firecrawl_configured,
        "searxng_configured": searxng_configured,
        "searxng_reachable": searxng_reachable,
        "alternate_format_recovery": true
    }))
}

async fn auth_middleware(req: Request, next: Next) -> Result<Response, StatusCode> {
    let token =
        std::env::var("INTERNAL_SERVICE_TOKEN").unwrap_or_else(|_| "local-dev-token".to_string());
    let auth_header = req.headers().get("X-Internal-Token").and_then(|h| h.to_str().ok());

    if let Some(auth_token) = auth_header {
        if auth_token == token {
            return Ok(next.run(req).await);
        }
    }

    Err(StatusCode::UNAUTHORIZED)
}

#[allow(dead_code)]
#[derive(Debug, Deserialize)]
struct GlobalConfig {
    coordinator: CoordinatorConfig,
}

#[allow(dead_code)]
#[derive(Debug, Deserialize)]
struct CoordinatorConfig {
    subagents: SubagentsConfig,
}

#[allow(dead_code)]
#[derive(Debug, Deserialize)]
struct SubagentsConfig {
    research: String,
}

fn load_research_port() -> u16 {
    if let Ok(port_str) = std::env::var("RESEARCH_API_PORT") {
        if let Ok(port) = port_str.parse::<u16>() {
            return port;
        }
    }
    if let Ok(url_str) = std::env::var("RESEARCH_API_URL") {
        if let Some(port_str) = url_str.rsplit(':').next() {
            if let Ok(port) = port_str.parse::<u16>() {
                return port;
            }
        }
    }
    8180
}

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new("info"))
        .with(tracing_subscriber::fmt::layer())
        .init();

    let port = load_research_port();
    let host = std::env::var("RESEARCH_API_HOST")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "0.0.0.0".to_string());
    let addr = format!("{}:{}", host, port);

    let app = Router::new()
        .route("/health", get(handle_health))
        .route("/research", post(handle_research))
        .route("/scrape", post(handle_scrape))
        .layer(middleware::from_fn(auth_middleware));

    let listener = tokio::net::TcpListener::bind(&addr).await.unwrap();
    info!(
        "Hive Research Service (Rust + Firecrawl + Direct HTTP + Official Format Recovery) listening on {}...",
        addr
    );
    axum::serve(listener, app).await.unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::header;

    async fn spawn_mock_gov_server() -> String {
        let app = Router::new()
            // Government publication landing page with official accessible HTML & CSV links
            .route(
                "/publications/annual-report",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                        r#"<html><head><title>Annual Gov Report</title></head><body>
                        <h1>Annual Report Landing</h1>
                        <p>Short overview.</p>
                        <a href="/publications/annual-report-accessible.html">View accessible HTML report</a>
                        <a href="/publications/annual-report.pdf">Download PDF</a>
                        <a href="https://evil.example.org/phishing.html">External</a>
                        </body></html>"#,
                    )
                }),
            )
            // Unreadable compressed/binary PDF (fails local extraction -> should fall back to companion .html!)
            .route(
                "/publications/annual-report.pdf",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "application/pdf")],
                        b"%PDF-1.7\n1 0 obj << /Filter /FlateDecode /Length 8 >> stream\n\x78\x9c\x01\x02\x03\x04\x05\x06\nendstream endobj\n%%EOF".to_vec(),
                    )
                }),
            )
            // Companion official HTML format for the PDF
            .route(
                "/publications/annual-report.html",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                        "<html><head><title>Annual Gov Report (HTML)</title></head><body><h1>Official Annual Report</h1><p>Verified fiscal year expenditure totaled 4.2 billion with 98.4% compliance across regional agencies and full audit sign-off.</p></body></html>",
                    )
                }),
            )
            .route(
                "/publications/annual-report-accessible.html",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                        "<html><head><title>Accessible Annual Report</title></head><body><h1>Accessible HTML Version</h1><p>This official accessible HTML publication contains the full findings, methodology, and verified budget allocations for FY2026.</p></body></html>",
                    )
                }),
            )
            // Procurement page with 0 table rows on HTML, linking to official CSV with 12 partial rows against 30 expected
            .route(
                "/procurement/suppliers",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                        r#"<html><head><title>Procurement Suppliers</title></head><body>
                        <h1>Approved Suppliers Portal</h1>
                        <p>Interactive table requires JS.</p>
                        <a href="/procurement/suppliers.csv">Download official suppliers CSV dataset</a>
                        </body></html>"#,
                    )
                }),
            )
            .route(
                "/procurement/suppliers.csv",
                get(|| async {
                    let mut csv = String::from("supplier_id,supplier_name,category,spend_usd\n");
                    for i in 1..=12 {
                        csv.push_str(&format!("SUP-{:03},Verified Vendor {},Logistics,{}\n", i, i, i * 10000));
                    }
                    ([(header::CONTENT_TYPE, "text/csv; charset=utf-8")], csv)
                }),
            )
            // Blocked PDF with no alternates -> fails load cleanly
            .route(
                "/restricted/secret.pdf",
                get(|| async { (StatusCode::FORBIDDEN, "403 Forbidden") }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{}", addr)
    }

    #[tokio::test]
    async fn direct_pdf_failure_recovers_via_companion_official_html() {
        let base = spawn_mock_gov_server().await;
        let client = build_http_client();
        let req = ScrapeRequest {
            url: format!("{}/publications/annual-report.pdf", base),
            expected_records: None,
            max_chars: Some(8000),
            try_alternate_formats: true,
        };

        let resp = execute_scrape_pipeline(&client, &req, "", true).await;
        assert!(resp.success, "Expected recovery via official HTML: {:?}", resp.diagnostics);
        assert!(resp.diagnostics.browsing_available);
        assert!(resp.diagnostics.request_attempted);
        assert!(resp.diagnostics.source_loaded);
        assert!(resp.diagnostics.extraction_succeeded);
        assert_eq!(resp.diagnostics.selected_format.as_deref(), Some("html"));
        assert!(
            resp.diagnostics
                .alternate_formats_tried
                .iter()
                .any(|a| a.url.ends_with("/annual-report.html") && a.extraction_succeeded),
            "Expected companion HTML alternate format to succeed"
        );
        let summary = resp.result.as_ref().unwrap().summary.as_str();
        assert!(summary.contains("4.2 billion"));
    }

    #[tokio::test]
    async fn gov_publication_landing_page_discovers_accessible_html_and_ignores_external_links() {
        let base = spawn_mock_gov_server().await;
        let client = build_http_client();
        let req = ScrapeRequest {
            url: format!("{}/publications/annual-report", base),
            expected_records: None,
            max_chars: Some(8000),
            try_alternate_formats: true,
        };

        let resp = execute_scrape_pipeline(&client, &req, "", true).await;
        assert!(resp.success);
        assert!(
            resp.diagnostics
                .alternate_formats_tried
                .iter()
                .all(|a| !a.url.contains("evil.example.org")),
            "Must never follow off-origin links"
        );
        let summary = resp.result.as_ref().unwrap().summary.as_str();
        assert!(summary.contains("verified budget allocations for FY2026"));
    }

    #[tokio::test]
    async fn procurement_portal_recovers_partial_csv_and_reports_missing_records() {
        let base = spawn_mock_gov_server().await;
        let client = build_http_client();
        let req = ScrapeRequest {
            url: format!("{}/procurement/suppliers", base),
            expected_records: Some(30),
            max_chars: Some(8000),
            try_alternate_formats: true,
        };

        let resp = execute_scrape_pipeline(&client, &req, "", true).await;
        assert!(resp.success);
        assert!(resp.diagnostics.browsing_available);
        assert!(resp.diagnostics.request_attempted);
        assert!(resp.diagnostics.source_loaded);
        assert!(resp.diagnostics.extraction_succeeded);
        assert_eq!(resp.diagnostics.selected_format.as_deref(), Some("csv"));
        assert_eq!(resp.diagnostics.expected_records, Some(30));
        assert_eq!(resp.diagnostics.verified_records_count, Some(12));
        assert_eq!(resp.diagnostics.missing_records_count, Some(18));
        assert_eq!(resp.diagnostics.failure_stage.as_deref(), Some("partial_records"));
        assert!(resp.partial_result.is_some());
        assert!(resp.result.as_ref().unwrap().summary.contains("SUP-012"));
    }

    #[tokio::test]
    async fn blocked_source_logs_all_four_diagnostic_stages_cleanly() {
        let base = spawn_mock_gov_server().await;
        let client = build_http_client();
        let req = ScrapeRequest {
            url: format!("{}/restricted/secret.pdf", base),
            expected_records: Some(30),
            max_chars: Some(4000),
            try_alternate_formats: true,
        };

        let resp = execute_scrape_pipeline(&client, &req, "", true).await;
        assert!(!resp.success);
        assert!(resp.diagnostics.browsing_available);
        assert!(resp.diagnostics.request_attempted);
        assert!(!resp.diagnostics.source_loaded);
        assert!(!resp.diagnostics.extraction_succeeded);
        assert_eq!(resp.diagnostics.failure_stage.as_deref(), Some("source_load_failed"));
        assert_eq!(resp.diagnostics.verified_records_count, Some(0));
        assert_eq!(resp.diagnostics.missing_records_count, Some(30));
    }
}
