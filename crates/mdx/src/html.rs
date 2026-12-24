use std::sync::LazyLock;

use lol_html::{Settings, element, html_content::ContentType, rewrite_str, text};
use regex::Regex;
use url::Url;

use crate::error::{MdxError, Result};

const LINK_ATTRIBUTES: &[&str] = &[
    "href",
    "src",
    "background",
    "background-image",
    "poster",
    "data",
    "action",
    "cite",
    "codebase",
    "usemap",
    "longdesc",
    "archive",
    "classid",
];

static CSS_URL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"url\(\s*(?:'([^']+)'|"([^"]+)"|([^'")\s]+))\s*\)"#)
        .expect("valid css url regex")
});

/// Streaming HTML & CSS link rewriter for MDict entry content.
///
/// Rewrites MDict-specific schemes (`entry://`, `sound://`, `file://`, and
/// relative resource paths) onto a caller-supplied HTTP base URL tagged with
/// the opaque `dict_id` so the local resource server can route requests safely.
pub struct MdxHtmlRewriter;

impl MdxHtmlRewriter {
    pub fn rewrite_html(html: &str, dict_id: &str, base_url: &str) -> Result<String> {
        Self::rewrite_html_with_css(html, dict_id, base_url, |_| None)
    }

    /// Single-pass HTML & CSS rewriter that optionally inlines `<link rel="stylesheet">`
    /// tags via `resolve_css`. Already-inlined CSS is emitted directly and is NOT
    /// re-parsed or re-scanned by the `<style>` text handler.
    pub fn rewrite_html_with_css<F>(
        html: &str,
        dict_id: &str,
        base_url: &str,
        mut resolve_css: F,
    ) -> Result<String>
    where
        F: FnMut(&str) -> Option<String>,
    {
        let selector = LINK_ATTRIBUTES
            .iter()
            .map(|attr| format!("*[{attr}]"))
            .collect::<Vec<_>>()
            .join(", ");

        let mut style_buf = String::new();
        let settings = Settings::new()
            .append_element_content_handler(element!(&selector, move |el| {
                if el.tag_name().eq_ignore_ascii_case("link")
                    && el
                        .get_attribute("rel")
                        .is_some_and(|r| {
                            r.split_ascii_whitespace()
                                .any(|tok| tok.eq_ignore_ascii_case("stylesheet"))
                        })
                    && let Some(href) = el.get_attribute("href")
                    && let Some(css) = resolve_css(&href)
                {
                    el.replace(&format!("<style>{css}</style>"), ContentType::Html);
                    return Ok(());
                }
                for &attr in LINK_ATTRIBUTES {
                    if let Some(value) = el.get_attribute(attr) {
                        let rewritten = Self::rewrite_url(&value, dict_id, base_url);
                        if rewritten != value {
                            el.set_attribute(attr, &rewritten)?;
                        }
                    }
                }
                Ok(())
            }))
            .append_element_content_handler(element!("*[style]", move |el| {
                if let Some(style) = el.get_attribute("style") {
                    let rewritten = Self::rewrite_css_urls(&style, dict_id, base_url);
                    if rewritten != style {
                        el.set_attribute("style", &rewritten)?;
                    }
                }
                Ok(())
            }))
            .append_element_content_handler(text!("style", move |t| {
                style_buf.push_str(t.as_str());
                if t.last_in_text_node() {
                    let rewritten = Self::rewrite_css_urls(&style_buf, dict_id, base_url);
                    if rewritten != style_buf {
                        t.replace(&rewritten, ContentType::Html);
                    } else if t.as_str().len() != style_buf.len() {
                        // Multiple chunks were buffered; emit the combined text once.
                        t.replace(&style_buf, ContentType::Html);
                    }
                    style_buf.clear();
                } else {
                    t.remove();
                }
                Ok(())
            }));

        rewrite_str(html, settings)
            .map_err(|e| MdxError::InvalidFormat(format!("HTML rewrite error: {e}")))
    }

    pub fn rewrite_url(url: &str, dict_id: &str, base_url: &str) -> String {
        let url = url.trim();
        if url.is_empty() || url.starts_with('#') {
            return url.to_string();
        }
        if let Some(frag) = url.strip_prefix("entry://#") {
            return format!("#{frag}");
        }
        if let Some(frag) = url.strip_prefix("entry:///#") {
            return format!("#{frag}");
        }

        const SCHEMES: &[(&str, &str, &str)] = &[
            ("entry://", "entry", "key"),
            ("entryx://", "entryx", "entry_no"),
            ("sound://", "sound", "key"),
            ("source://", "source", "entry_no"),
            ("file://", "mdd", "key"),
        ];

        for &(scheme, action, param_name) in SCHEMES {
            if let Some(rest) = url.strip_prefix(scheme) {
                let (path_part, fragment_part) = match rest.find('#') {
                    Some(i) => (&rest[..i], Some(&rest[i + 1..])),
                    None => (rest, None),
                };
                let decoded = if path_part.contains('%') {
                    percent_encoding::percent_decode_str(path_part)
                        .decode_utf8()
                        .unwrap_or(path_part.into())
                        .into_owned()
                } else {
                    path_part.to_string()
                };
                let clean_path = if action == "mdd" || action == "sound" {
                    if decoded.starts_with('/') {
                        decoded
                    } else {
                        format!("/{decoded}")
                    }
                } else {
                    decoded.trim_start_matches('/').to_string()
                };

                if let Some(out) =
                    build_service_url(base_url, action, dict_id, param_name, &clean_path, fragment_part)
                {
                    return out;
                }
            }
        }

        // Preserve external / standard schemes (http:, https:, data:, mailto:, javascript:, etc.).
        let prefix = url.get(..13).unwrap_or(url);
        if prefix.contains(':') {
            return url.to_string();
        }

        // Relative resource path → map onto `/mdd`.
        let file_url = if url.starts_with('/') {
            format!("file://{url}")
        } else {
            format!("file:///{url}")
        };
        if let Ok(parsed) = Url::parse(&file_url) {
            let decoded_path = percent_encoding::percent_decode_str(parsed.path())
                .decode_utf8()
                .unwrap_or(parsed.path().into())
                .into_owned();
            if let Some(out) = build_service_url(
                base_url,
                "mdd",
                dict_id,
                "key",
                &decoded_path,
                parsed.fragment(),
            ) {
                return out;
            }
        }

        url.to_string()
    }

    pub fn rewrite_css_urls(css: &str, dict_id: &str, base_url: &str) -> String {
        CSS_URL_REGEX
            .replace_all(css, |caps: &regex::Captures| {
                let raw = caps
                    .get(2)
                    .or_else(|| caps.get(1))
                    .or_else(|| caps.get(3))
                    .map(|m| m.as_str())
                    .unwrap_or("");
                let rewritten = Self::rewrite_url(raw, dict_id, base_url);
                format!("url(\"{}\")", rewritten.replace('"', "%22"))
            })
            .into_owned()
    }
}

fn build_service_url(
    base_url: &str,
    action: &str,
    dict_id: &str,
    param_name: &str,
    value: &str,
    fragment: Option<&str>,
) -> Option<String> {
    let base = base_url.trim_end_matches('/');
    let mut out = Url::parse(&format!("{base}/{action}")).ok()?;
    {
        let mut qp = out.query_pairs_mut();
        if !dict_id.is_empty() {
            qp.append_pair("dict", dict_id);
        }
        qp.append_pair(param_name, value);
    }
    if let Some(frag) = fragment {
        out.set_fragment(Some(frag));
    }
    // Keep leading `/` readable for dictionary JS deriving relative asset URLs.
    Some(out.to_string().replace("key=%2F", "key=/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_mdict_schemes_and_preserves_external() {
        let base = "http://127.0.0.1:9999/tok/service/";
        assert_eq!(
            MdxHtmlRewriter::rewrite_url("entry://hello world", "3", base),
            "http://127.0.0.1:9999/tok/service/entry?dict=3&key=hello+world"
        );
        assert_eq!(
            MdxHtmlRewriter::rewrite_url("sound://uk/cat.mp3", "3", base),
            "http://127.0.0.1:9999/tok/service/sound?dict=3&key=/uk%2Fcat.mp3"
        );
        assert_eq!(
            MdxHtmlRewriter::rewrite_url("img/pic.png", "3", base),
            "http://127.0.0.1:9999/tok/service/mdd?dict=3&key=/img%2Fpic.png"
        );
        assert_eq!(
            MdxHtmlRewriter::rewrite_url("entry://#sec1", "3", base),
            "#sec1"
        );
        assert_eq!(
            MdxHtmlRewriter::rewrite_url("https://example.com/a", "3", base),
            "https://example.com/a"
        );
        assert_eq!(
            MdxHtmlRewriter::rewrite_url("data:image/png;base64,AA==", "3", base),
            "data:image/png;base64,AA=="
        );
    }

    #[test]
    fn rewrites_urls_inside_style_blocks_without_escaping_css() {
        let base = "http://127.0.0.1:9999/tok/service/";
        let input = r#"<style>@font-face{src:url('fonts/dict.woff2')}.a > .b{background:url(img/bg.png);color:#333}</style><div class="a"><span class="b">hi</span></div>"#;
        let out = MdxHtmlRewriter::rewrite_html(input, "2", base).unwrap();
        assert!(out.contains("http://127.0.0.1:9999/tok/service/mdd?dict=2&key=/fonts%2Fdict.woff2"));
        assert!(out.contains("http://127.0.0.1:9999/tok/service/mdd?dict=2&key=/img%2Fbg.png"));
        assert!(out.contains(".a > .b"), "CSS child combinator must not be HTML-escaped: {out}");
        assert!(!out.contains("&amp;key="), "query amp inside <style> must not be escaped: {out}");
    }

    #[test]
    fn rewrite_html_with_css_inlines_stylesheet_in_single_pass() {
        let base = "http://127.0.0.1:9999/tok/service/";
        let mut calls = 0usize;
        let input = r#"<link rel="stylesheet" href="oald.css"><img src="pic.png"><a href="entry://cat">cat</a>"#;
        let out = MdxHtmlRewriter::rewrite_html_with_css(input, "1", base, |href| {
            calls += 1;
            assert_eq!(href, "oald.css");
            Some(MdxHtmlRewriter::rewrite_css_urls(
                ".a > .b { background: url(bg.png); }",
                "1",
                base,
            ))
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert!(out.contains(r#"<style>.a > .b { background: url("http://127.0.0.1:9999/tok/service/mdd?dict=1&key=/bg.png"); }</style>"#));
        assert!(out.contains(r#"src="http://127.0.0.1:9999/tok/service/mdd?dict=1&amp;key=/pic.png""#)
            || out.contains(r#"src="http://127.0.0.1:9999/tok/service/mdd?dict=1&key=/pic.png""#));
        assert!(out.contains("entry?dict=1&amp;key=cat") || out.contains("entry?dict=1&key=cat"));
    }
}
