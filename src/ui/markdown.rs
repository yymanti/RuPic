//! 纯 Rust 轻量级 Markdown 渲染器（用于 egui AI 输出面板与对话模式）

use eframe::egui::{self, text::LayoutJob, Color32, CornerRadius, FontId, Margin, Stroke, TextFormat};

use crate::ui::theme;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSpan<'a> {
    Plain(&'a str),
    Bold(&'a str),
    Italic(&'a str),
    Code(&'a str),
    Link { label: &'a str, url: &'a str },
}

/// UTF-8 安全的行内 Markdown 解析器
pub fn parse_inline_spans(input: &str) -> Vec<InlineSpan<'_>> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut plain_start = 0;

    while i < len {
        // `code`
        if bytes[i] == b'`' {
            if let Some(rel) = input[i + 1..].find('`') {
                if plain_start < i {
                    out.push(InlineSpan::Plain(&input[plain_start..i]));
                }
                let end = i + 1 + rel;
                out.push(InlineSpan::Code(&input[i + 1..end]));
                i = end + 1;
                plain_start = i;
                continue;
            }
        }
        // **bold**
        if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'*' {
            if let Some(rel) = input[i + 2..].find("**") {
                if rel > 0 {
                    if plain_start < i {
                        out.push(InlineSpan::Plain(&input[plain_start..i]));
                    }
                    let end = i + 2 + rel;
                    out.push(InlineSpan::Bold(&input[i + 2..end]));
                    i = end + 2;
                    plain_start = i;
                    continue;
                }
            }
        }
        // __bold__
        if i + 1 < len && bytes[i] == b'_' && bytes[i + 1] == b'_' {
            if let Some(rel) = input[i + 2..].find("__") {
                if rel > 0 {
                    if plain_start < i {
                        out.push(InlineSpan::Plain(&input[plain_start..i]));
                    }
                    let end = i + 2 + rel;
                    out.push(InlineSpan::Bold(&input[i + 2..end]));
                    i = end + 2;
                    plain_start = i;
                    continue;
                }
            }
        }
        // *italic*
        if bytes[i] == b'*' {
            if let Some(rel) = input[i + 1..].find('*') {
                if rel > 0 {
                    if plain_start < i {
                        out.push(InlineSpan::Plain(&input[plain_start..i]));
                    }
                    let end = i + 1 + rel;
                    out.push(InlineSpan::Italic(&input[i + 1..end]));
                    i = end + 1;
                    plain_start = i;
                    continue;
                }
            }
        }
        // [label](url)
        if bytes[i] == b'[' {
            if let Some(close_bracket) = input[i + 1..].find("](") {
                let url_start = i + 1 + close_bracket + 2;
                if let Some(close_paren) = input[url_start..].find(')') {
                    if plain_start < i {
                        out.push(InlineSpan::Plain(&input[plain_start..i]));
                    }
                    let label = &input[i + 1..i + 1 + close_bracket];
                    let url = &input[url_start..url_start + close_paren];
                    out.push(InlineSpan::Link { label, url });
                    i = url_start + close_paren + 1;
                    plain_start = i;
                    continue;
                }
            }
        }

        // 按 UTF-8 字符边界步进
        let ch_len = input[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }

    if plain_start < len {
        out.push(InlineSpan::Plain(&input[plain_start..len]));
    }
    out
}

fn build_inline_job(text: &str, base_size: f32, base_color: Color32, force_bold: bool) -> LayoutJob {
    let mut job = LayoutJob::default();
    let code_bg = theme::bg_canvas();
    let accent = theme::accent();
    let base_font = if force_bold {
        FontId::proportional(base_size)
    } else {
        FontId::proportional(base_size)
    };

    for span in parse_inline_spans(text) {
        match span {
            InlineSpan::Plain(s) => {
                job.append(
                    s,
                    0.0,
                    TextFormat {
                        font_id: base_font.clone(),
                        color: base_color,
                        ..Default::default()
                    },
                );
            }
            InlineSpan::Bold(s) => {
                job.append(
                    s,
                    0.0,
                    TextFormat {
                        font_id: FontId::proportional(base_size),
                        color: theme::text_primary(),
                        ..Default::default()
                    },
                );
            }
            InlineSpan::Italic(s) => {
                job.append(
                    s,
                    0.0,
                    TextFormat {
                        font_id: FontId::proportional(base_size),
                        color: base_color,
                        italics: true,
                        ..Default::default()
                    },
                );
            }
            InlineSpan::Code(s) => {
                job.append(
                    s,
                    0.0,
                    TextFormat {
                        font_id: FontId::monospace((base_size - 0.5).max(10.0)),
                        color: accent,
                        background: code_bg,
                        ..Default::default()
                    },
                );
            }
            InlineSpan::Link { label, .. } => {
                job.append(
                    label,
                    0.0,
                    TextFormat {
                        font_id: FontId::proportional(base_size),
                        color: accent,
                        underline: Stroke::new(1.0_f32, accent),
                        ..Default::default()
                    },
                );
            }
        }
    }
    job
}

fn is_hr(trimmed: &str) -> bool {
    if trimmed.len() < 3 {
        return false;
    }
    let mut chars = trimmed.chars().filter(|c| !c.is_whitespace());
    let Some(first) = chars.next() else {
        return false;
    };
    if !matches!(first, '-' | '*' | '_') {
        return false;
    }
    let mut count = 1;
    for ch in chars {
        if ch != first {
            return false;
        }
        count += 1;
    }
    count >= 3
}

fn parse_ordered_item(trimmed: &str) -> Option<(&str, &str)> {
    let dot_pos = trimmed.find(". ")?;
    if dot_pos == 0 || dot_pos > 4 {
        return None;
    }
    let num = &trimmed[..dot_pos];
    if num.chars().all(|c| c.is_ascii_digit()) {
        Some((num, &trimmed[dot_pos + 2..]))
    } else {
        None
    }
}

fn is_table_separator(line: &str) -> bool {
    let t = line.trim().trim_matches('|');
    if t.is_empty() || !t.contains('-') {
        return false;
    }
    t.split('|').all(|cell| {
        let c = cell.trim();
        !c.is_empty() && c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
    })
}

fn split_table_row(line: &str) -> Vec<&str> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}

/// 在 egui UI 中渲染基础 Markdown 文本（标题、粗体、斜体、行内代码、代码块、列表、引用、分割线、表格）
pub fn render_markdown(ui: &mut egui::Ui, text: &str) {
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    let mut table_seq = 0usize;
    let text_color = theme::text_primary();
    let muted = theme::text_muted();

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        // 空行
        if trimmed.is_empty() {
            ui.add_space(4.0);
            i += 1;
            continue;
        }

        // 围栏代码块 ```
        if trimmed.starts_with("```") {
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1; // 跳过结束 ```
            }
            let code_text = code_lines.join("\n");
            egui::Frame::new()
                .fill(theme::bg_canvas())
                .corner_radius(CornerRadius::same(6))
                .stroke(Stroke::new(1.0_f32, theme::border_subtle()))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(code_text)
                                .font(FontId::monospace(11.5))
                                .color(text_color),
                        )
                        .wrap()
                        .selectable(true),
                    );
                });
            ui.add_space(4.0);
            continue;
        }

        // 水平分割线
        if is_hr(trimmed) {
            ui.add_space(3.0);
            ui.separator();
            ui.add_space(3.0);
            i += 1;
            continue;
        }

        // 标题 # .. ####
        if let Some(rest) = trimmed.strip_prefix("#### ") {
            ui.add_space(4.0);
            let job = build_inline_job(rest, 12.5, text_color, true);
            ui.add(egui::Label::new(job).wrap().selectable(true));
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("### ") {
            ui.add_space(5.0);
            let job = build_inline_job(rest, 13.5, text_color, true);
            ui.add(egui::Label::new(job).wrap().selectable(true));
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            ui.add_space(6.0);
            let job = build_inline_job(rest, 14.5, text_color, true);
            ui.add(egui::Label::new(job).wrap().selectable(true));
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            ui.add_space(6.0);
            let job = build_inline_job(rest, 16.0, text_color, true);
            ui.add(egui::Label::new(job).wrap().selectable(true));
            i += 1;
            continue;
        }

        // 表格
        if trimmed.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1]) {
            let headers = split_table_row(line);
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim().contains('|') && !lines[i].trim().is_empty() {
                rows.push(split_table_row(lines[i]));
                i += 1;
            }
            let gid = ui.id().with(("md_table", table_seq));
            table_seq += 1;
            egui::Grid::new(gid).striped(true).spacing([12.0, 4.0]).show(ui, |ui| {
                for h in &headers {
                    ui.label(egui::RichText::new(*h).strong().size(12.0).color(text_color));
                }
                ui.end_row();
                for r in &rows {
                    for cell in r {
                        let job = build_inline_job(cell, 12.0, text_color, false);
                        ui.add(egui::Label::new(job).wrap().selectable(true));
                    }
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
            continue;
        }

        // 引用块 >
        if let Some(rest) = trimmed.strip_prefix("> ").or_else(|| trimmed.strip_prefix('>')) {
            ui.horizontal(|ui| {
                let (bar, _) = ui.allocate_exact_size(egui::vec2(3.0, 16.0), egui::Sense::hover());
                ui.painter().rect_filled(bar, 1.5, theme::accent());
                let job = build_inline_job(rest, 12.0, muted, false);
                ui.add(egui::Label::new(job).wrap().selectable(true));
            });
            i += 1;
            continue;
        }

        // 无序列表 - / * / +
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(egui::RichText::new("•").size(12.0).color(theme::accent()));
                let job = build_inline_job(rest, 12.0, text_color, false);
                ui.add(egui::Label::new(job).wrap().selectable(true));
            });
            i += 1;
            continue;
        }

        // 有序列表 1. / 2.
        if let Some((num, rest)) = parse_ordered_item(trimmed) {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!("{num}."))
                        .size(12.0)
                        .color(theme::accent()),
                );
                let job = build_inline_job(rest, 12.0, text_color, false);
                ui.add(egui::Label::new(job).wrap().selectable(true));
            });
            i += 1;
            continue;
        }

        // 普通段落
        let job = build_inline_job(line, 12.0, text_color, false);
        ui.add(egui::Label::new(job).wrap().selectable(true));
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_inline_spans_mixed_utf8() {
        let spans = parse_inline_spans("这是**粗体**和`代码`以及*斜体*，链接[文档](https://example.com)");
        assert_eq!(
            spans,
            vec![
                InlineSpan::Plain("这是"),
                InlineSpan::Bold("粗体"),
                InlineSpan::Plain("和"),
                InlineSpan::Code("代码"),
                InlineSpan::Plain("以及"),
                InlineSpan::Italic("斜体"),
                InlineSpan::Plain("，链接"),
                InlineSpan::Link {
                    label: "文档",
                    url: "https://example.com"
                },
            ]
        );
    }

    #[test]
    fn test_parse_inline_spans_unclosed_markers() {
        let spans = parse_inline_spans("未闭合**粗体与`代码");
        assert_eq!(spans, vec![InlineSpan::Plain("未闭合**粗体与`代码")]);
    }

    #[test]
    fn test_block_helpers() {
        assert!(is_hr("---"));
        assert!(is_hr("* * *"));
        assert!(!is_hr("--"));
        assert_eq!(parse_ordered_item("12. 测试"), Some(("12", "测试")));
        assert_eq!(parse_ordered_item("abc. 测试"), None);
        assert!(is_table_separator("| --- | :---: |"));
        assert!(!is_table_separator("| foo | bar |"));
    }
}
