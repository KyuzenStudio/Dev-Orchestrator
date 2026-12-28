use super::*;
use orchestrator_app::ServiceInfo;
use orchestrator_core::State;

fn runtime_detail(state: &State) -> Option<String> {
    let (Status::Running, Some(pid)) = (state.status, state.pid) else {
        return None;
    };
    Some(match state.started_at {
        Some(started) => format!("PID {pid} · {} UTC", utc(started)),
        None => format!("PID {pid}"),
    })
}

fn directory_label(root: &Path, directory: &Path) -> String {
    let separator = std::path::MAIN_SEPARATOR;
    match directory.strip_prefix(root) {
        Ok(path) if path.as_os_str().is_empty() => ".".into(),
        Ok(path) => format!(".{separator}{}", path.display()),
        Err(_) => match directory.file_name() {
            Some(name) => format!("…{separator}{}", name.to_string_lossy()),
            None => directory.display().to_string(),
        },
    }
}

fn service_summary(root: &Path, service: &ServiceInfo) -> String {
    let program = Path::new(&service.program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&service.program);
    let location = directory_label(root, Path::new(&service.directory));
    format!("{}  ·  {program}  ·  {location}", service.id)
}

fn address_controls(endpoint: &Endpoint, font: &'static str, cx: &Context<Workspace>) -> Div {
    let address = endpoint.address().to_owned();
    let controls = row().gap_1();
    let controls = if let Some(url) = endpoint.browser_url() {
        controls.child(
            Button::new("open-address")
                .accessibility_label(address.clone())
                .child(
                    div()
                        .font_family(font)
                        .text_xs()
                        .max_w(px(138.))
                        .truncate()
                        .child(address.clone()),
                )
                .link()
                .small()
                .tab_stop(true)
                .tooltip(format!("Open {url} in browser"))
                .on_click(move |_, _, cx| cx.open_url(&url)),
        )
    } else {
        controls.child(
            caption(format!("TCP {address}"))
                .max_w(px(138.))
                .font_family(font)
                .truncate(),
        )
    };
    controls.child(
        icon_button(
            cx,
            "Copy address",
            IconName::Copy,
            format!("Copy {address}"),
            CopyAddress(address),
        )
        .ghost(),
    )
}

impl Workspace {
    pub(super) fn dashboard_view(&self, board: &Dashboard, cx: &Context<Self>) -> Div {
        let busy = self.pending.is_some();
        let count = |status| {
            self.states
                .iter()
                .filter(|state| state.status == status)
                .count()
        };
        let running = count(Status::Running);
        let stopping_all = self.stop_all_total.is_some();
        let stopping = count(Status::Stopping);
        let failed = count(Status::Failed);
        column()
            .size_full()
            .child(
                column()
                    .flex_shrink_0()
                    .px_5()
                    .mt_4()
                    .mb_2()
                    .gap_3()
                    .child(
                        row()
                            .child(
                                column()
                                    .flex_1()
                                    .gap_1()
                                    .child(title(board.project.name.clone()).truncate())
                                    .child(
                                        caption(board.project.root.display().to_string())
                                            .font_family(self.mono_font)
                                            .truncate(),
                                    ),
                            )
                            .child(
                                icon_button(
                                    cx,
                                    "Reload",
                                    IconName::RefreshCw,
                                    "Reload project",
                                    Open(board.project.root.clone()),
                                )
                                .ghost()
                                .disabled(self.locked()),
                            )
                            .child(
                                icon_button(
                                    cx,
                                    "Configure",
                                    IconName::Settings2,
                                    "Edit project configuration",
                                    Edit,
                                )
                                .ghost()
                                .disabled(self.locked()),
                            )
                            .child(
                                button(cx, "Start all", Control(Action::Start, None))
                                    .icon(IconName::Play)
                                    .primary()
                                    .disabled(busy || running == self.states.len()),
                            )
                            .child(
                                button(cx, "Stop all", Show(Page::Stop))
                                    .icon(IconName::Square)
                                    .disabled(busy || !self.active()),
                            ),
                    )
                    .child(
                        row()
                            .gap_3()
                            .child(self.section_label("SERVICES"))
                            .child(caption(format!("{} total", self.states.len())))
                            .child(if stopping_all {
                                caption(format!("{running} queued")).text_color(rgb(WARNING))
                            } else {
                                caption(format!("{running} running"))
                                    .when(running > 0, |label| label.text_color(rgb(SUCCESS)))
                            })
                            .when(stopping > 0, |summary| {
                                summary.child(
                                    caption(format!("{stopping} stopping"))
                                        .text_color(rgb(WARNING)),
                                )
                            })
                            .child(
                                caption(format!("{failed} failed"))
                                    .when(failed > 0, |label| label.text_color(rgb(ERROR))),
                            )
                            .child(div().flex_1().h(px(1.)).bg(rgb(BORDER)))
                            .child(
                                button(cx, "Add Service", AddService)
                                    .icon(IconName::Plus)
                                    .disabled(self.locked() || board.services.len() >= 64),
                            )
                            .child(
                                button(
                                    cx,
                                    if self.trusted {
                                        "Inspect commands"
                                    } else {
                                        "Review & trust"
                                    },
                                    Show(Page::Review(None)),
                                )
                                .ghost()
                                .icon(IconName::Eye)
                                .disabled(busy),
                            ),
                    ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    v_resizable("dashboard-split")
                        .with_state(&self.split)
                        .child(
                            resizable_panel()
                                .size_range(px(140.)..Pixels::MAX)
                                .child(self.services(board, cx)),
                        )
                        .child(
                            resizable_panel()
                                .size(px(280.))
                                .size_range(px(170.)..Pixels::MAX)
                                .child(self.terminal(cx)),
                        ),
                ),
            )
    }

    fn services(&self, board: &Dashboard, cx: &Context<Self>) -> Stateful<Div> {
        let busy = self.pending.is_some();
        column()
            .size_full()
            .px_5()
            .pb_4()
            .id("services")
            .overflow_y_scroll()
            .children(board.services.iter().enumerate().map(|(index, service)| {
                let state = &self.states[index];
                let running = state.status == Status::Running;
                let queued = running && self.stop_all_total.is_some();
                let tone = match state.status {
                    Status::Running if queued => WARNING,
                    Status::Running => SUCCESS,
                    Status::Failed => ERROR,
                    Status::Starting | Status::Stopping => WARNING,
                    _ => MUTED,
                };
                let control = |label, icon, action| {
                    icon_button(
                        cx,
                        label,
                        icon,
                        format!("{label} {}", service.name),
                        Control(action, Some(service.id.clone())),
                    )
                    .ghost()
                };
                let actions = row()
                    .gap_1()
                    .flex_shrink_0()
                    .w(px(120.))
                    .justify_end()
                    .when(
                        matches!(
                            state.status,
                            Status::Stopped | Status::Exited | Status::Failed
                        ),
                        |bar| {
                            bar.child(
                                control("Start", IconName::Play, Action::Start).disabled(busy),
                            )
                        },
                    )
                    .when(running && !queued, |bar| {
                        bar.child(control("Stop", IconName::Square, Action::Stop).disabled(busy))
                            .child(
                                control("Restart", IconName::RotateCw, Action::Restart)
                                    .disabled(busy),
                            )
                            .child(div().w(px(1.)).h(px(14.)).bg(rgb(BORDER)))
                            .child(
                                icon_button(
                                    cx,
                                    "Logs",
                                    IconName::SquareTerminal,
                                    format!("Show logs for {}", service.name),
                                    Logs(Some(service.id.clone())),
                                )
                                .ghost()
                                .when(
                                    self.console.service.as_ref() == Some(&service.id),
                                    |button| button.secondary(),
                                ),
                            )
                    });
                let status = column()
                    .w(px(144.))
                    .flex_shrink_0()
                    .items_end()
                    .child(
                        row()
                            .child(div().size(px(6.)).rounded_md().bg(rgb(tone)))
                            .child(div().text_size(px(13.)).text_color(rgb(tone)).child(
                                if queued {
                                    "Queued to stop".to_owned()
                                } else {
                                    format!("{:?}", state.status)
                                },
                            )),
                    )
                    .when_some(runtime_detail(state), |area, detail| {
                        area.child(caption(detail).text_size(px(11.)))
                    });
                let dependencies = if service.dependencies.is_empty() {
                    "Independent".into()
                } else {
                    format!("Requires {}", service.dependencies.join(", "))
                };
                let paths = format!(
                    "{} ({})\nProgram: {}\nDirectory: {}",
                    service.name, service.id, service.program, service.directory
                );
                let identity = column()
                    .flex_1()
                    .id("service-info")
                    .tooltip(move |window, cx| Tooltip::new(paths.clone()).build(window, cx))
                    .child(
                        row()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(15.))
                                    .child(service.name.clone()),
                            )
                            .when(self.compact, |line| {
                                line.child(
                                    caption(service.id.clone())
                                        .font_family(self.mono_font)
                                        .min_w_0()
                                        .truncate(),
                                )
                            })
                            .when(!self.compact && !service.description.is_empty(), |line| {
                                line.child(
                                    caption(service.description.clone())
                                        .flex_1()
                                        .min_w_0()
                                        .truncate(),
                                )
                            }),
                    )
                    .when(!self.compact, |info| {
                        info.child(
                            caption(service_summary(&board.project.root, service))
                                .font_family(self.mono_font)
                                .truncate(),
                        )
                    });
                column()
                    .id(("service", index))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .hover(|style| style.bg(rgb(PANEL)))
                    .px_2()
                    .py_2()
                    .child(
                        row()
                            .gap_3()
                            .child(identity)
                            .child(
                                column()
                                    .w(relative(0.17))
                                    .child(
                                        caption(format!("Stage {}", service.level))
                                            .text_color(rgb(TEXT)),
                                    )
                                    .when(!self.compact, |stage| {
                                        stage.child(
                                            caption(dependencies.clone())
                                                .truncate()
                                                .id("dependencies")
                                                .tooltip(move |window, cx| {
                                                    Tooltip::new(dependencies.clone())
                                                        .build(window, cx)
                                                }),
                                        )
                                    }),
                            )
                            .child(row().w(px(170.)).justify_end().when_some(
                                service.endpoint.as_ref().or(state.endpoint.as_ref()),
                                |line, endpoint| {
                                    line.child(address_controls(endpoint, self.mono_font, cx))
                                },
                            ))
                            .child(status)
                            .child(actions),
                    )
                    .when_some(state.error.as_ref(), |area, error| {
                        area.child(caption(error.message.clone()).text_color(rgb(ERROR)))
                    })
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{Path, State, Status, directory_label, runtime_detail};

    #[test]
    fn runtime_detail_is_only_shown_for_running_services() {
        let running = State {
            status: Status::Running,
            pid: Some(42),
            ..State::default()
        };
        assert_eq!(runtime_detail(&running).as_deref(), Some("PID 42"));
        let stopping = State {
            status: Status::Stopping,
            ..running
        };
        assert_eq!(runtime_detail(&stopping), None);
        for status in [Status::Stopped, Status::Exited, Status::Failed] {
            let state = State {
                status,
                exit_code: Some(1),
                ..State::default()
            };
            assert_eq!(runtime_detail(&state), None);
        }
    }

    #[test]
    fn working_directory_labels_distinguish_local_and_external_paths() {
        let root = Path::new("workspace/project");
        let separator = std::path::MAIN_SEPARATOR;
        assert_eq!(directory_label(root, root), ".");
        assert_eq!(
            directory_label(root, &root.join("fe")),
            format!(".{separator}fe")
        );
        assert_eq!(
            directory_label(root, Path::new("workspace/project-tools/sshcon")),
            format!("…{separator}sshcon")
        );
    }
}
