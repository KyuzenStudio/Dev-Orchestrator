use super::*;

fn suggestion(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|term| lower.contains(term));
    if has(&[
        "eaddrinuse",
        "address already in use",
        "port is already",
        "occupied port",
        "10048",
    ]) {
        Some("Choose another port or close the application using it.")
    } else if has(&["permission", "access denied", "access is denied", "eacces"]) {
        Some("Check file and working folder permissions.")
    } else if has(&["not found", "program is installed", "executable", "enoent"]) {
        Some("Check the executable path, PATH and working folder.")
    } else if has(&["is not running", "dependency", "prerequisite"]) {
        Some("Start the required services and verify their readiness checks.")
    } else if has(&["refused", "timed out", "connection", "econnreset"]) {
        Some("Check the host, port and whether the upstream service is listening.")
    } else if has(&[
        "build failed",
        "compilation failed",
        "error cs",
        "could not compile",
        "failed to compile",
    ]) {
        Some("Fix the first compiler error, then rebuild the project.")
    } else {
        None
    }
}

impl Workspace {
    pub(crate) fn commands(&self, cx: &App) -> Vec<(String, Intent)> {
        let query = self.palette.read(cx).value().to_lowercase();
        let mut commands = vec![("Workspace settings".into(), Show(Page::Settings))];
        if !self.locked() {
            commands.push(("Add project".into(), Show(Page::Add)));
        }
        for project in &self.projects {
            if !self
                .dashboard
                .as_ref()
                .is_some_and(|board| board.project.root == project.root)
            {
                commands.push((
                    format!("Open project · {}", project.name),
                    Open(project.root.clone()),
                ));
            }
        }
        if let Some(board) = &self.dashboard {
            if !self.locked() {
                commands.push(("Edit project configuration".into(), Edit));
                commands.push((
                    "Add service".into(),
                    OpenService(crate::form::ServiceEdit::Add),
                ));
            }
            commands.extend([
                ("Search logs".into(), Search),
                ("View all logs".into(), Logs(None)),
                ("Open error center".into(), Show(Page::Errors)),
            ]);
            if board.services.iter().any(|service| !service.task) {
                commands.push(("Start all services".into(), Control(Action::Start, None)));
            }
            if self.active() {
                commands.push(("Stop all services".into(), Show(Page::Stop)));
            }
            for (name, items) in &board.profiles {
                commands.push((
                    format!("Run {name} · {}", items.join(", ")),
                    Control(Action::Profile, Some(name.clone())),
                ));
            }
            for (service, state) in board.services.iter().zip(&self.states) {
                let label = format!("{} ({})", service.name, service.id);
                commands.push((
                    format!("View logs · {label}"),
                    Logs(Some(service.id.clone())),
                ));
                if state.active() {
                    commands.push((
                        format!("Stop · {label}"),
                        Control(Action::Stop, Some(service.id.clone())),
                    ));
                    if !service.task {
                        commands.push((
                            format!("Restart · {label}"),
                            Control(Action::Restart, Some(service.id.clone())),
                        ));
                    }
                } else {
                    commands.push((
                        format!("Start · {label}"),
                        Control(Action::Start, Some(service.id.clone())),
                    ));
                }
            }
        }
        commands.retain(|(name, _)| {
            query
                .split_whitespace()
                .all(|term| name.to_lowercase().contains(term))
        });
        commands
    }

    pub(super) fn palette_view(&self, cx: &Context<Self>) -> Div {
        let commands = self.commands(cx);
        column()
            .child(self.section_label("COMMAND PALETTE"))
            .child(Input::new(&self.palette))
            .when(commands.is_empty(), |panel| {
                panel.child(caption("No matching actions"))
            })
            .children(
                commands
                    .into_iter()
                    .enumerate()
                    .skip(self.choice.saturating_sub(6))
                    .take(7)
                    .map(|(index, (label, _))| {
                        action_button(cx, ("command", index), Command(index))
                            .label(label)
                            .ghost()
                            .when(index == self.choice, |button| button.secondary())
                    }),
            )
            .child(caption("↑ ↓  Navigate     Enter  Run     Esc  Dismiss"))
    }

    pub(super) fn error_center(&self, cx: &Context<Self>) -> Div {
        let mut list = column()
            .gap_3()
            .id("failures")
            .max_h(px(330.))
            .overflow_y_scroll();
        let mut count = 0;
        if let Some(board) = &self.dashboard {
            for (service, state) in board.services.iter().zip(&self.states) {
                let Some(error) = &state.error else {
                    continue;
                };
                count += 1;
                let rows = self
                    .console
                    .rows
                    .iter()
                    .rev()
                    .filter(|row| row.line.service == service.id)
                    .take_while(|row| {
                        row.line.stream != Stream::System || row.line.text != "Starting process"
                    });
                let mut fallback = None;
                let mut found = None;
                for row in rows {
                    if row.line.stream == Stream::System && row.line.text != error.message {
                        continue;
                    }
                    if let Some(hint) = suggestion(&row.line.text) {
                        found = Some((row, hint));
                        break;
                    }
                    if fallback.is_none()
                        || (fallback.is_some_and(|previous: &std::rc::Rc<Row>| {
                            previous.line.stream == Stream::System
                        }) && row.line.stream != Stream::System)
                    {
                        fallback = Some(row);
                    }
                }
                let line = found.map(|(row, _)| row).or(fallback);
                let hint = found
                    .map(|(_, hint)| hint)
                    .or_else(|| suggestion(&error.message))
                    .unwrap_or("Review the latest output for this process.");
                list = list.child(
                    column()
                        .flex_shrink_0()
                        .gap_1()
                        .child(service.name.clone())
                        .child(caption(error.message.clone()).text_color(rgb(ERROR)))
                        .when_some(line, |panel, row| {
                            panel.child(
                                caption(format!("{}  {}", row.stamp, row.line.text))
                                    .truncate()
                                    .font_family(self.mono_font),
                            )
                        })
                        .child(caption(hint))
                        .child(
                            button(
                                cx,
                                format!("Show logs · {}", service.id),
                                Locate(service.id.clone(), line.map(|row| row.line.seq)),
                            )
                            .ghost(),
                        ),
                );
            }
        }
        column()
            .child(
                row()
                    .justify_between()
                    .child(title("Error center"))
                    .child(button(cx, "Back", Show(Page::Home))),
            )
            .when(count == 0, |area| {
                area.child(caption("No current failures."))
            })
            .child(list)
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn suggestions_cover_common_failures() {
    for message in [
        "EADDRINUSE",
        "permission denied",
        "executable not found",
        "is not running",
        "connection refused",
        "build failed",
    ] {
        assert!(suggestion(message).is_some());
    }
    assert!(suggestion("Server ready").is_none());
}
