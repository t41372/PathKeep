//! An assistant's reply, from Markdown to HTML, and the escaping every other
//! piece of conversation text goes through. The reader renders GitHub-flavoured
//! Markdown (tables, strikethrough, task lists), so this does too.
//!
//! Only the tags written here are active. Whatever the conversation holds,
//! raw HTML included, reaches the page as escaped text, and a link keeps its
//! address only when it is `http` or `https`: an exported file must not run
//! anything a model or a tool wrote, even years later in another browser.
//!
//! Responsibilities: that conversion and HTML escaping. Not responsible for:
//! where the reply goes on the page (`rows.rs`).
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::io::{Result, Write};

/// Writes `text` with `& < > " '` escaped, so it is safe as element text and
/// as a quoted attribute value. Streams: a tool output can be megabytes.
pub(super) fn escaped(out: &mut dyn Write, text: &str) -> Result<()> {
    let bytes = text.as_bytes();
    let mut start = 0;
    for (i, byte) in bytes.iter().enumerate() {
        let entity: &[u8] = match byte {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            b'"' => b"&quot;",
            b'\'' => b"&#39;",
            _ => continue,
        };
        out.write_all(&bytes[start..i])?;
        out.write_all(entity)?;
        start = i + 1;
    }
    out.write_all(&bytes[start..])
}

pub(super) fn markdown(out: &mut dyn Write, text: &str) -> Result<()> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    // The first row of a table is its head; the rest of its rows are the body.
    let mut in_head = false;
    for event in Parser::new_ext(text, options) {
        let tag: &str = match event {
            Event::Start(Tag::Paragraph) => "<p>",
            Event::End(TagEnd::Paragraph) => "</p>",
            Event::Start(Tag::Heading { level, .. }) => {
                write!(out, "<{level}>")?;
                continue;
            }
            Event::End(TagEnd::Heading(level)) => {
                write!(out, "</{level}>")?;
                continue;
            }
            Event::Start(Tag::BlockQuote(_)) => "<blockquote>",
            Event::End(TagEnd::BlockQuote(_)) => "</blockquote>",
            Event::Start(Tag::CodeBlock(_)) => "<pre><code>",
            Event::End(TagEnd::CodeBlock) => "</code></pre>",
            // Raw HTML is shown as the text it is, keeping its lines.
            Event::Start(Tag::HtmlBlock) => "<p class=\"raw\">",
            Event::End(TagEnd::HtmlBlock) => "</p>",
            Event::Start(Tag::List(None)) => "<ul>",
            Event::Start(Tag::List(Some(1))) => "<ol>",
            Event::Start(Tag::List(Some(first))) => {
                write!(out, "<ol start=\"{first}\">")?;
                continue;
            }
            Event::End(TagEnd::List(true)) => "</ol>",
            Event::End(TagEnd::List(false)) => "</ul>",
            Event::Start(Tag::Item) => "<li>",
            Event::End(TagEnd::Item) => "</li>",
            Event::TaskListMarker(done) => {
                if done {
                    "<input type=\"checkbox\" disabled checked> "
                } else {
                    "<input type=\"checkbox\" disabled> "
                }
            }
            Event::Start(Tag::Table(_)) => "<table>",
            Event::End(TagEnd::Table) => "</tbody></table>",
            Event::Start(Tag::TableHead) => {
                in_head = true;
                "<thead><tr>"
            }
            Event::End(TagEnd::TableHead) => {
                in_head = false;
                "</tr></thead><tbody>"
            }
            Event::Start(Tag::TableRow) => "<tr>",
            Event::End(TagEnd::TableRow) => "</tr>",
            Event::Start(Tag::TableCell) => {
                if in_head {
                    "<th>"
                } else {
                    "<td>"
                }
            }
            Event::End(TagEnd::TableCell) => {
                if in_head {
                    "</th>"
                } else {
                    "</td>"
                }
            }
            Event::Start(Tag::Strong) => "<strong>",
            Event::End(TagEnd::Strong) => "</strong>",
            Event::Start(Tag::Emphasis) => "<em>",
            Event::End(TagEnd::Emphasis) => "</em>",
            Event::Start(Tag::Strikethrough) => "<del>",
            Event::End(TagEnd::Strikethrough) => "</del>",
            Event::Start(Tag::Link { dest_url, .. }) => {
                if let Ok(url) = url::Url::parse(&dest_url)
                    && matches!(url.scheme(), "https" | "http")
                {
                    out.write_all(b"<a href=\"")?;
                    escaped(out, url.as_str())?;
                    out.write_all(b"\" rel=\"noreferrer\">")?;
                } else {
                    out.write_all(b"<a>")?;
                }
                continue;
            }
            Event::End(TagEnd::Link) => "</a>",
            // An image would be fetched from somewhere: its alt text stands in.
            Event::SoftBreak => "\n",
            Event::HardBreak => "<br>",
            Event::Rule => "<hr>",
            Event::Code(code) => {
                out.write_all(b"<code>")?;
                escaped(out, &code)?;
                out.write_all(b"</code>")?;
                continue;
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                escaped(out, &text)?;
                continue;
            }
            _ => continue,
        };
        out.write_all(tag.as_bytes())?;
    }
    Ok(())
}
