use super::ERROR;
use gpui_kit::{base::input::RopeExt, component::input::EditorState, prelude::*, *};

fn short_message(message: &str) -> &str {
    let hint = if message.starts_with("Service ") || message.starts_with("Line ") {
        message.split_once(": ").map_or(message, |(_, hint)| hint)
    } else {
        message
    };
    hint.split_once(". ").map_or(hint, |(first, _)| first)
}

fn visible_hints(input: &EditorState) -> Vec<(Bounds<Pixels>, SharedString)> {
    let mut hints = Vec::new();
    let mut previous = None;
    for issue in input.diagnostics().into_iter().flat_map(|set| set.iter()) {
        let line = issue.diagnostic.range.start.line as usize;
        if previous == Some(line) || input.row_bounds(line).is_none() {
            continue;
        }
        let end = input.text().line_end_offset(line);
        if let Some(bounds) = input.range_to_bounds(&(end..end)) {
            previous = Some(line);
            hints.push((bounds, issue.message.clone()));
        }
    }
    hints
}

pub(super) fn inline_hints(editor: Entity<EditorState>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            for (end, message) in visible_hints(editor.read(cx)) {
                if end.top() < bounds.top() || end.bottom() > bounds.bottom() {
                    continue;
                }
                let origin = end.origin + point(px(22.), px(0.));
                let available = bounds.right() - origin.x - px(18.);
                for label in [format!("— {}", short_message(&message)), "— Error".into()] {
                    let mut run = window.text_style().to_run(label.len());
                    run.color = rgb(ERROR).into();
                    let line = window
                        .text_system()
                        .shape_line(label.into(), px(12.), &[run], None);
                    if line.width <= available {
                        if let Err(error) =
                            line.paint(origin, end.size.height, TextAlign::Left, None, window, cx)
                        {
                            eprintln!("Could not draw configuration hint: {error}");
                        }
                        break;
                    }
                }
            }
        },
    )
    .absolute()
    .inset_0()
}
