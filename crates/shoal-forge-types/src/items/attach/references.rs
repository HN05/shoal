use std::{ops::Range, path::Path};

use super::Attachment;

pub fn resolve_references(body: &str, attachments: &[Attachment], dirs: &[&Path]) -> String {
    let attached = |target: &str| {
        let candidate = dirs
            .iter()
            .map(|dir| dir.join(target))
            .find(|candidate| candidate.exists())?;
        let candidate = candidate.canonicalize().ok()?;
        attachments
            .iter()
            .find(|attachment| attachment.path.canonicalize().ok() == Some(candidate.clone()))
    };
    replace_images(body, |image| {
        let attachment = attached(image.target)?;
        Some(format!("![{}](<{}>)", image.alt, attachment.path.display()))
    })
}

pub fn retarget(body: &str, attachments: &[Attachment], copies: &[Attachment]) -> String {
    replace_images(body, |image| {
        let index = attachments
            .iter()
            .position(|attachment| Path::new(image.target) == attachment.path)?;
        Some(format!(
            "![{}](<{}>)",
            image.alt,
            copies[index].path.display()
        ))
    })
}

/// An image reference in Markdown, `![alt](target)`, at `range` of its body.
pub struct Image<'a> {
    range: Range<usize>,
    pub alt: &'a str,
    pub target: &'a str,
}

pub fn replace_images(body: &str, mut replace: impl FnMut(&Image) -> Option<String>) -> String {
    let mut out = String::with_capacity(body.len());
    let mut copied = 0;
    for image in images(body) {
        if let Some(text) = replace(&image) {
            out.push_str(&body[copied..image.range.start]);
            out.push_str(&text);
            copied = image.range.end;
        }
    }
    out.push_str(&body[copied..]);
    out
}

fn images(body: &str) -> Vec<Image<'_>> {
    let code = code_ranges(body);
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = body[from..].find("![").map(|offset| from + offset) {
        from = start + 2;
        if let Some(range) = code.iter().find(|range| range.contains(&start)) {
            from = range.end;
            continue;
        }
        if let Some(image) = image_at(body, start) {
            from = image.range.end;
            found.push(image);
        }
    }
    found
}

fn code_ranges(body: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut fence: Option<(char, usize, usize)> = None;
    let mut prose = 0;
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let end = offset + line.len();
        let marker = fence_marker(line);
        match (fence, marker) {
            (None, Some((c, len))) => {
                ranges.extend(code_spans(body, prose..offset));
                fence = Some((c, len, offset));
            }
            (Some((c, len, start)), Some((closing, closing_len)))
                if closing == c
                    && closing_len >= len
                    && line.trim()[closing_len..].trim().is_empty() =>
            {
                ranges.push(start..end);
                fence = None;
                prose = end;
            }
            _ => {}
        }
        offset = end;
    }
    match fence {
        Some((_, _, start)) => ranges.push(start..body.len()),
        None => ranges.extend(code_spans(body, prose..body.len())),
    }
    ranges
}

fn fence_marker(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let c = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let len = trimmed.chars().take_while(|&next| next == c).count();
    (len >= 3).then_some((c, len))
}

fn code_spans(body: &str, within: Range<usize>) -> Vec<Range<usize>> {
    let text = &body[within.clone()];
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find('`').map(|offset| from + offset) {
        let len = text[start..].chars().take_while(|&c| c == '`').count();
        let mut search = start + len;
        let close = loop {
            let Some(next) = text[search..].find('`').map(|offset| search + offset) else {
                break None;
            };
            let run = text[next..].chars().take_while(|&c| c == '`').count();
            if run == len {
                break Some(next + run);
            }
            search = next + run;
        };
        match close {
            Some(end) => {
                spans.push(within.start + start..within.start + end);
                from = end;
            }
            // An unmatched run is literal backticks.
            None => from = start + len,
        }
    }
    spans
}

fn image_at(body: &str, start: usize) -> Option<Image<'_>> {
    let line_end = body[start..]
        .find('\n')
        .map_or(body.len(), |end| start + end);
    let line = &body[..line_end];
    let alt_start = start + 2;
    let alt_end = alt_start + line[alt_start..].find("](")?;
    let alt = &line[alt_start..alt_end];
    if alt.contains(['[', ']']) {
        return None;
    }
    let target_start = alt_end + 2;
    let (target, after) = match line[target_start..].strip_prefix('<') {
        Some(rest) => {
            let end = rest.find('>')?;
            (&rest[..end], target_start + 1 + end + 1)
        }
        None => {
            let end = line[target_start..]
                .find(|c: char| c == ')' || c.is_whitespace())
                .map_or(line.len(), |end| target_start + end);
            (&line[target_start..end], end)
        }
    };
    let close = after + line[after..].find(')')?;
    // Only a title may come between the target and the closing parenthesis.
    let title = line[after..close].trim();
    if !title.is_empty() && !title.starts_with(['"', '\'', '(']) {
        return None;
    }
    Some(Image {
        range: start..close + 1,
        alt,
        target,
    })
}

#[cfg(test)]
mod tests;
