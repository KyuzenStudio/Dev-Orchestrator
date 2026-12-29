mod actions;
mod dashboard;
mod diagnostics;
mod form;
mod settings;
mod welcome;

use crate::{
    app::{
        Intent::{self, *},
        Launch, Page, Workspace,
    },
    console::*,
};
use gpui_kit::{
    base::FocusTrapElement,
    component::{
        Disableable, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        input::{Editor, Input},
        menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
        resizable_panel,
        tooltip::Tooltip,
        v_resizable,
    },
    prelude::*,
    *,
};
use orchestrator_app::{Dashboard, projects::ProjectChange};
use orchestrator_core::{Action, Endpoint, Status, Stream};

use std::{
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};

const BORDER: u32 = 0x292e36;
const BASE: u32 = 0x0e1116;
const PANEL: u32 = 0x14181f;
const ORANGE: u32 = 0xffb358;

struct ProjectDrag {
    root: PathBuf,
    pinned: bool,
    index: usize,
}

struct ProjectPreview(String);

impl Render for ProjectPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(rgb(0x252b34))
            .border_1()
            .border_color(rgb(ORANGE))
            .rounded_md()
            .px_2()
            .py_1()
            .text_sm()
            .max_w(px(200.))
            .truncate()
            .child(self.0.clone())
    }
}

static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../assets/icon.png").to_vec(),
    ))
});

impl Workspace {
    fn section_label(&self, label: &'static str) -> Div {
        caption(label)
            .font_family(self.mono_font)
            .text_size(px(11.))
    }

    fn section(&self, label: &'static str) -> Div {
        row()
            .gap_3()
            .child(self.section_label(label))
            .child(div().flex_1().h(px(1.)).bg(rgb(BORDER)))
    }

    fn launch_row(&self, icon: impl Into<Icon>, label: &str, shortcut: String) -> Div {
        row()
            .w_full()
            .gap_3()
            .font_family(self.ui_font)
            .text_size(px(15.))
            .child(Icon::new(icon).with_size(px(16.)).text_color(rgb(MUTED)))
            .child(div().flex_1().min_w_0().truncate().child(label.to_owned()))
            .child(caption(shortcut).font_family(self.mono_font))
    }
}

fn row() -> Div {
    div().flex().flex_row().items_center().gap_2()
}
fn column() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
fn caption(text: impl Into<SharedString>) -> Div {
    div().text_color(rgb(MUTED)).text_xs().child(text.into())
}
fn title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(21.))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}
fn action_button(cx: &Context<Workspace>, id: impl Into<ElementId>, intent: Intent) -> Button {
    Button::new(id)
        .small()
        .tab_stop(true)
        .on_click(cx.listener(move |view, _, window, cx| view.handle(intent.clone(), window, cx)))
}

fn button(cx: &Context<Workspace>, label: impl Into<String>, intent: Intent) -> Button {
    let label = label.into();
    action_button(cx, label.clone(), intent).label(label)
}

fn icon_button(
    cx: &Context<Workspace>,
    id: &'static str,
    icon: IconName,
    hint: impl Into<SharedString>,
    intent: Intent,
) -> Button {
    let hint = hint.into();
    action_button(cx, id, intent)
        .icon(icon)
        .accessibility_label(hint.clone())
        .tooltip(hint)
}

fn menu_item(
    weak: WeakEntity<Workspace>,
    label: impl Into<SharedString>,
    intent: Intent,
) -> PopupMenuItem {
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        let _ = weak.update(cx, |view, cx| view.handle(intent.clone(), window, cx));
    })
}

fn modal(focus: &FocusHandle, content: Div) -> impl IntoElement + use<> {
    column()
        .absolute()
        .inset_0()
        .occlude()
        .bg(rgba(0x00000033))
        .items_center()
        .justify_center()
        .child(
            content
                .id("modal-panel")
                .test_support()
                .w(relative(0.9))
                .max_w(px(460.))
                .p_5()
                .gap_3()
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgb(0x39424e))
                .shadow_lg()
                .rounded_lg(),
        )
        .focus_trap("modal-overlay", focus)
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let confirming = self.page.is_confirmation();
        let background = match self.page {
            Page::Exit => &self.previous,
            _ => &self.page,
        };
        let page = match background {
            Page::Editor => self.editor_view(cx),
            Page::Settings => self.settings_view(cx),
            Page::Add | Page::Review(_) | Page::Remove(_) if !confirming => self.dialog(cx),
            _ => self
                .dashboard
                .as_ref()
                .map_or_else(|| self.welcome(cx), |board| self.dashboard_view(board, cx)),
        };
        column()
            .size_full()
            .relative()
            .bg(rgb(BASE))
            .text_color(rgb(TEXT))
            .text_sm()
            .font_family(self.ui_font)
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(self.dashboard.is_some(), |shell| {
                        shell.child(self.sidebar(cx))
                    })
                    .child(
                        column()
                            .flex_1()
                            .when_some(self.problem.as_ref(), |area, error| {
                                area.child(
                                    row()
                                        .bg(rgb(0x3a222e))
                                        .p_2()
                                        .text_color(rgb(ERROR))
                                        .child(div().flex_1().child(error.clone()))
                                        .child(button(cx, "Dismiss", Dismiss).ghost()),
                                )
                            })
                            .child(page),
                    ),
            )
            .when(
                self.dashboard.is_some() || *background == Page::Editor,
                |shell| {
                    shell.child(
                        row()
                            .h(px(26.))
                            .flex_shrink_0()
                            .px_4()
                            .bg(rgb(PANEL))
                            .border_t_1()
                            .border_color(rgb(BORDER))
                            .justify_between()
                            .child(caption(if let Some(progress) = self.stop_progress() {
                                progress
                            } else if let Some(label) = self.pending {
                                format!("{label}…")
                            } else if self.notice.is_empty() {
                                "Manual startup".into()
                            } else {
                                self.notice.clone()
                            }))
                            .child(caption(if self.dashboard.is_none() {
                                "No project selected"
                            } else if self.trusted {
                                "Trusted project   ·   Ctrl+Shift+P for commands"
                            } else {
                                "Review required before starting"
                            })),
                    )
                },
            )
            .when(confirming, |shell| {
                shell.child(modal(&self.confirmation_focus, self.confirmation(cx)))
            })
    }
}

impl Workspace {
    fn terminal(&self, cx: &Context<Self>) -> Div {
        let console = &self.console;
        let search = self.search.read(cx).value();
        let rows = console.visible(&search);
        let count = rows.len();
        let detail = rows
            .iter()
            .find(|row| console.selected.contains(&row.line.seq))
            .cloned();
        let selected = console.selected.clone();
        let weak = cx.weak_entity();
        let list = uniform_list("output", count, move |range, _, _| {
            range
                .map(|index| {
                    let item = &rows[index];
                    let seq = item.line.seq;
                    let weak = weak.clone();
                    row()
                        .id(("log", seq as usize))
                        .px_4()
                        .h(px(23.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(PANEL)))
                        .when(selected.contains(&seq), |line| line.bg(rgb(0x283c57)))
                        .child(caption(item.stamp.clone()).w(px(68.)))
                        .child(
                            div()
                                .w(px(118.))
                                .truncate()
                                .text_color(rgb(BLUE))
                                .child(item.line.service.clone()),
                        )
                        .child(caption(format!("{:?}", item.line.stream)).w(px(58.)))
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_color(rgb(item.color()))
                                .child(item.line.text.clone()),
                        )
                        .on_click(move |_, window, cx| {
                            let _ =
                                weak.update(cx, |view, cx| view.handle(Select(seq), window, cx));
                        })
                })
                .collect()
        })
        .size_full()
        .track_scroll(&console.scroll);
        let service_view = cx.weak_entity();
        let streams_view = cx.weak_entity();
        let services = self
            .dashboard
            .as_ref()
            .unwrap()
            .services
            .iter()
            .map(|service| service.id.clone())
            .collect::<Vec<_>>();
        let filter_button = |id: &'static str, label: String| {
            Button::new(id)
                .small()
                .ghost()
                .tab_stop(true)
                .accessibility_label(label.clone())
                .child(div().max_w(px(114.)).truncate().child(label))
                .child(
                    Icon::new(IconName::ChevronDown)
                        .with_size(px(12.))
                        .text_color(rgb(MUTED)),
                )
        };
        let service_menu = filter_button(
            "services-filter",
            console
                .service
                .clone()
                .unwrap_or_else(|| "All services".into()),
        )
        .dropdown_menu(move |menu, _, _| {
            let mut menu = menu.item(menu_item(service_view.clone(), "All services", Logs(None)));
            for id in &services {
                menu = menu.item(menu_item(
                    service_view.clone(),
                    id.clone(),
                    Logs(Some(id.clone())),
                ));
            }
            menu
        });
        let stream_menu = filter_button(
            "stream-filter",
            console
                .stream
                .map_or_else(|| "All streams".into(), |stream| format!("{stream:?}")),
        )
        .dropdown_menu(move |menu, _, _| {
            let mut menu = menu.item(menu_item(streams_view.clone(), "All streams", Filter(None)));
            for stream in [Stream::Stdout, Stream::Stderr, Stream::System] {
                menu = menu.item(menu_item(
                    streams_view.clone(),
                    format!("{stream:?}"),
                    Filter(Some(stream)),
                ));
            }
            menu
        });
        let pause = if console.paused {
            icon_button(cx, "Resume", IconName::Play, "Resume log display", Pause).secondary()
        } else {
            icon_button(cx, "Pause", IconName::Pause, "Pause log display", Pause).ghost()
        };
        let copy = if console.selected.is_empty() {
            icon_button(cx, "Copy", IconName::Copy, "Copy filtered logs", Copy)
        } else {
            icon_button(cx, "Copy rows", IconName::Copy, "Copy selected rows", Copy)
        };
        let toolbar = row()
            .bg(rgb(PANEL))
            .h(px(40.))
            .flex_shrink_0()
            .px_3()
            .gap_1()
            .child(
                Icon::new(IconName::SquareTerminal)
                    .with_size(px(15.))
                    .text_color(rgb(MUTED)),
            )
            .child(self.section_label("OUTPUT").px_1())
            .child(div().w(px(1.)).h(px(14.)).bg(rgb(BORDER)))
            .child(service_menu)
            .child(stream_menu)
            .child(
                div().flex_1().min_w_0().flex().justify_end().px_2().child(
                    div()
                        .w_full()
                        .max_w(px(330.))
                        .child(Input::new(&self.search).small()),
                ),
            )
            .child(pause)
            .child(
                button(
                    cx,
                    if console.follow {
                        "Following"
                    } else {
                        "Follow"
                    },
                    Follow,
                )
                .icon(IconName::ArrowDown)
                .ghost()
                .when(console.follow, |button| button.secondary()),
            )
            .child(copy.disabled(count == 0).ghost())
            .child(button(cx, "Clear", Clear).ghost());
        let mut summary = format!(
            "UTC   ·   {count} {}",
            if count == 1 { "line" } else { "lines" }
        );
        if !console.selected.is_empty() {
            summary.push_str(&format!("   ·   {} selected", console.selected.len()));
        }
        if console.dropped > 0 {
            summary.push_str(&format!("   ·   {} evicted", console.dropped));
        }
        let output = div()
            .flex_1()
            .min_h_0()
            .font_family(self.mono_font)
            .text_size(px(13.));
        let output = if count == 0 {
            let message = if console.paused {
                "Output paused"
            } else if console.service.is_some() || console.stream.is_some() || !search.is_empty() {
                "No output matches the current filters"
            } else {
                "No output yet"
            };
            output
                .flex()
                .items_center()
                .justify_center()
                .child(caption(message))
        } else {
            output.child(list)
        };
        column()
            .size_full()
            .bg(rgb(0x0b0e12))
            .child(toolbar)
            .child(output)
            .when_some(detail, |area, item| {
                area.child(
                    div()
                        .id("log-detail")
                        .px_4()
                        .py_1()
                        .bg(rgb(PANEL))
                        .font_family(self.mono_font)
                        .text_xs()
                        .max_h(px(58.))
                        .overflow_y_scroll()
                        .child(item.line.text.clone()),
                )
            })
            .child(
                row()
                    .px_4()
                    .py_1()
                    .justify_between()
                    .flex_shrink_0()
                    .child(
                        caption(summary)
                            .font_family(self.mono_font)
                            .text_size(px(11.)),
                    )
                    .when(console.paused, |footer| {
                        footer.child(caption("Paused").text_color(rgb(WARNING)))
                    })
                    .when(count > 0 && !console.paused, |footer| {
                        footer.child(caption("Click rows to select"))
                    }),
            )
    }

    fn editor_view(&self, cx: &Context<Self>) -> Div {
        let busy = self.pending.is_some();
        if let Some(form) = &self.form
            && let Some(service) = &form.service
        {
            return self.service_view(form, service, cx);
        }
        let diagnostics = self
            .editor
            .read(cx)
            .diagnostics()
            .filter(|_| self.form.is_none());
        column()
            .flex_1()
            .p_5()
            .gap_3()
            .child(
                row()
                    .child(title("Configuration"))
                    .child(div().flex_1())
                    .child(
                        button(
                            cx,
                            if self.form.is_some() {
                                "Edit TOML"
                            } else {
                                "Use form"
                            },
                            ToggleEditor,
                        )
                        .ghost()
                        .disabled(busy),
                    )
                    .child(
                        button(cx, "Discard & close", Show(Page::Home))
                            .icon(IconName::Close)
                            .disabled(busy),
                    )
                    .child(
                        button(cx, "Validate", Validate)
                            .icon(IconName::CircleCheck)
                            .disabled(busy),
                    )
                    .child(
                        button(cx, "Save", Save)
                            .icon(IconName::Check)
                            .primary()
                            .tooltip("Ctrl+S")
                            .disabled(busy),
                    ),
            )
            .child(
                row()
                    .child(
                        caption(
                            self.editing
                                .join("dev-orchestrator.toml")
                                .display()
                                .to_string(),
                        )
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                    )
                    .when_some(diagnostics.filter(|set| !set.is_empty()), |row, set| {
                        let first = set.iter().next().unwrap();
                        let position = first.diagnostic.range.start;
                        let count = set.len();
                        let noun = if count == 1 { "error" } else { "errors" };
                        row.child(
                            Button::new("config-errors")
                                .small()
                                .ghost()
                                .tab_stop(true)
                                .disabled(busy)
                                .label(format!("{count} {noun} · Line {}", position.line + 1))
                                .tooltip(first.message.clone())
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.editor.update(cx, |input, cx| {
                                        input.set_cursor_position(position, window, cx)
                                    });
                                })),
                        )
                    }),
            )
            .when_some(self.form.as_ref(), |page, form| {
                page.child(self.project_form(form, cx))
            })
            .when(self.form.is_none(), |page| {
                page.child(
                    caption("Raw TOML may contain secrets. Changes require review before the next start.")
                        .text_color(rgb(WARNING)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .font_family(self.mono_font)
                        .child(Editor::new(&self.editor).size_full().disabled(busy))
                        .child(diagnostics::inline_hints(self.editor.clone())),
                )
            })
    }

    fn confirmation(&self, cx: &Context<Self>) -> Div {
        let busy = self.pending.is_some();
        let (heading, message, back, confirm) = match &self.page {
            Page::Exit => (
                "Close Dev Orchestrator?",
                div().child("Stop all managed processes and discard any unsaved edits?"),
                self.previous.clone(),
                button(cx, "Stop and exit", Quit),
            ),
            Page::Switch { root, name, .. } => (
                "Switch projects?",
                column().gap_1()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(name.clone()))
                    .child(caption(root.display().to_string()).truncate())
                    .child(div().mt_2().child("Keep this project running in the background, or stop it first. Switching never starts new services.")),
                Page::Home,
                button(cx, "Stop & Switch", StopAndSwitch),
            ),
            Page::Conflict(_,details)=>("Check listening ports",column().gap_2().child("Another process may already be using these ports. It will not be stopped.").child(div().id("conflicts").max_h(px(210.)).overflow_y_scroll().child(details.clone())).child(button(cx,"Copy details",CopyAddress(details.clone())).ghost()),Page::Home,button(cx,"Start anyway",StartAnyway)),
            Page::Palette=>return self.palette_view(cx),
            Page::Errors=>return self.error_center(cx),
            Page::Stop => (
                "Stop all services?",
                div().child("Services stop before their dependencies. After the timeout, remaining processes and their children are stopped by force."),
                Page::Home,
                action_button(cx, "confirm-stop-all", Control(Action::Stop, None))
                    .label("Stop all"),
            ),
            _ => unreachable!(),
        };
        column().child(title(heading)).child(message).child(
            row()
                .mt_1()
                .justify_end()
                .child(button(cx, "Back", Show(back)).disabled(busy))
                .when(matches!(self.page, Page::Switch { .. }), |bar| {
                    bar.child(
                        button(cx, "Keep running", KeepRunning)
                            .primary()
                            .disabled(busy),
                    )
                })
                .child(confirm.danger().disabled(busy)),
        )
    }

    fn dialog(&self, cx: &Context<Self>) -> Div {
        let busy = self.pending.is_some();
        let back = button(cx, "Back", Show(Page::Home)).disabled(busy);
        let panel = column()
            .w(relative(0.9))
            .max_w(px(790.))
            .max_h(relative(0.94))
            .bg(rgb(PANEL))
            .rounded_lg()
            .border_1()
            .border_color(rgb(BORDER))
            .p_6()
            .gap_4();
        let content = match self.page {
            Page::Add => panel
                .child(title("Add project"))
                .child("Choose a folder. New configurations never overwrite existing files.")
                .child(
                    row()
                        .child(back)
                        .child(button(cx, "New configuration", Choose(true)).disabled(busy))
                        .child(
                            button(cx, "Open existing", Choose(false))
                                .primary()
                                .disabled(busy),
                        ),
                ),
            Page::Review(ref launch) => {
                let board = self.dashboard.as_ref().unwrap();
                let can_run = launch
                    .as_ref()
                    .is_some_and(|requested| requested.target.is_some())
                    || board.services.iter().any(|service| !service.task);
                let label = match launch {
                    Some(Launch {
                        action: Action::Start,
                        target: Some(id),
                    }) if board
                        .services
                        .iter()
                        .any(|service| service.id == *id && service.task) =>
                    {
                        "Trust & run task"
                    }
                    Some(Launch {
                        action: Action::Restart,
                        target: None,
                    }) => "Trust & restart all",
                    Some(Launch {
                        action: Action::Profile,
                        ..
                    }) => "Trust & start profile",
                    Some(Launch {
                        action: Action::Restart,
                        ..
                    }) => "Trust & restart service",
                    Some(Launch {
                        target: Some(_), ..
                    }) => "Trust & start service",
                    _ => "Trust & start all",
                };
                let run = launch.clone().unwrap_or(Launch {
                    action: Action::Start,
                    target: None,
                });
                panel.child(title(format!("Review  /  {}",board.project.name)))
                    .child(caption(board.project.root.display().to_string()))
                    .child(div().text_color(rgb(WARNING)).child("Programs run with your Windows permissions. Trust covers all services in this folder and is remembered until the configuration changes."))
                    .child(column().gap_3().id("review").overflow_y_scroll().children(board.services.iter().map(|service|{
                        column().flex_shrink_0().gap_1().p_3().rounded_md().bg(rgb(BASE))
                            .child(format!("{}   ·   Stage {}   /   {}",service.name,service.level,service.id))
                            .when(service.task,|card|card.child(caption("Quick task · manual only")))
                            .when_some(service.readiness.as_ref(),|card,check|card.child(caption(format!("Readiness: {check}"))))
                            .when(service.restart_limit>0,|card|card.child(caption(format!("Automatic restarts: up to {}",service.restart_limit)).text_color(rgb(WARNING))))
                            .when(service.shell,|card|card.child(div().text_color(rgb(WARNING)).child("Explicit shell: its arguments can execute scripts and additional commands.")))
                            .child(div().font_family(self.mono_font).text_color(rgb(BLUE)).child(format!("{:?}   {:?}",service.program,service.args)))
                            .child(caption(service.directory.clone())).child(caption(format!("Environment keys: {}",service.env_keys.join(", "))))
                    })))
                    .when_some(run.target.as_ref(), |panel, id| panel.child(caption(format!("Selected: {id} and its required dependencies"))))
                    .child(row().child(back).when(!self.trusted,|actions|actions
                        .when(launch.is_none(), |actions| actions.child(button(cx, "Trust only", Approve(None)).disabled(busy)))
                        .when(can_run,|actions|actions.child(button(cx,label,Approve(Some(run))).primary().disabled(busy)))))
            }
            Page::Remove(index) => panel
                .child(title(format!("Remove {}?", self.projects[index].name)))
                .child("Only the project listing will be removed. Project files stay on disk.")
                .child(
                    row().child(back).child(
                        button(cx, "Remove project", Remove(index))
                            .danger()
                            .disabled(busy),
                    ),
                ),
            _ => unreachable!(),
        };
        column()
            .flex_1()
            .items_center()
            .justify_center()
            .child(content)
    }

    fn project_menu(
        &self,
        index: usize,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone + use<> {
        let weak = cx.weak_entity();
        let entry = &self.projects[index];
        let path = entry.root.clone();
        let pinned = entry.pinned;
        let neighbor = |offset| {
            index
                .checked_add_signed(offset)
                .and_then(|target| self.projects.get(target))
                .filter(|target| target.pinned == pinned)
                .map(|target| target.root.clone())
        };
        let above = neighbor(-1);
        let below = neighbor(1);
        let busy = self.page != Page::Home || self.pending.is_some();
        let running = self.active();
        let switching = running
            && self
                .dashboard
                .as_ref()
                .is_some_and(|board| board.project.root != path);
        move |menu, _, _| {
            let move_item = |label, target| {
                menu_item(
                    weak.clone(),
                    label,
                    Arrange(path.clone(), ProjectChange::MoveTo(target)),
                )
                .disabled(busy)
            };
            menu.item(
                menu_item(
                    weak.clone(),
                    if switching {
                        "Stop & Switch…"
                    } else {
                        "Open / reload"
                    },
                    Open(path.clone()),
                )
                .disabled(busy || (running && !switching)),
            )
            .item(
                menu_item(
                    weak.clone(),
                    if pinned {
                        "Unpin project"
                    } else {
                        "Pin project"
                    },
                    Arrange(path.clone(), ProjectChange::Pin(!pinned)),
                )
                .icon(if pinned {
                    assets::IconName::PinOff
                } else {
                    assets::IconName::Pin
                })
                .disabled(busy),
            )
            .when_some(above.clone(), |menu, target| {
                menu.item(move_item("Move up", target).icon(assets::IconName::ArrowUp))
            })
            .when_some(below.clone(), |menu, target| {
                menu.item(move_item("Move down", target).icon(assets::IconName::ArrowDown))
            })
            .separator()
            .item(
                menu_item(weak.clone(), "Remove…", Show(Page::Remove(index)))
                    .disabled(busy || running),
            )
        }
    }

    fn project_row(&self, index: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let entry = &self.projects[index];
        let arrange = self.page == Page::Home && self.pending.is_none();
        let active = self
            .dashboard
            .as_ref()
            .is_some_and(|board| board.project.root == entry.root);
        let menu = self.project_menu(index, cx);
        let path = entry.root.display().to_string();
        let pinned = entry.pinned;
        let target = entry.root.clone();
        let name = entry.name.clone();
        let folder = row()
            .w_full()
            .h(px(32.))
            .font_family(self.ui_font)
            .text_sm()
            .child(
                Icon::new(if pinned {
                    assets::IconName::Pin
                } else if active {
                    assets::IconName::FolderOpen
                } else {
                    assets::IconName::Folder
                })
                .with_size(px(15.))
                .text_color(rgb(if active || pinned { ORANGE } else { MUTED })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(entry.name.clone()),
            )
            .when_some(
                self.background
                    .iter()
                    .find(|project| project.root == entry.root),
                |line, project| {
                    line.child(
                        caption(format!(
                            "● {}",
                            project.states.iter().filter(|state| state.active()).count()
                        ))
                        .text_color(rgb(SUCCESS)),
                    )
                },
            );
        row()
            .id(("project", index))
            .flex_shrink_0()
            .rounded_md()
            .when(active, |item| item.bg(rgb(0x252b34)))
            .when(arrange, |item| {
                item.drag_over::<ProjectDrag>(move |style, drag, _, _| {
                    if drag.pinned != pinned || drag.index == index {
                        return style;
                    }
                    let style = style.border_color(rgb(ORANGE));
                    if drag.index < index {
                        style.border_b_2()
                    } else {
                        style.border_t_2()
                    }
                })
                .on_drop(cx.listener(
                    move |view, drag: &ProjectDrag, window, cx| {
                        if drag.pinned == pinned && drag.root != target {
                            view.handle(
                                Arrange(drag.root.clone(), ProjectChange::MoveTo(target.clone())),
                                window,
                                cx,
                            );
                        }
                    },
                ))
            })
            .child(
                div()
                    .id(("project-label", index))
                    .flex_1()
                    .min_w_0()
                    .when(arrange, |label| {
                        label.on_drag(
                            ProjectDrag {
                                root: entry.root.clone(),
                                pinned,
                                index,
                            },
                            move |_, _, _, cx| cx.new(|_| ProjectPreview(name.clone())),
                        )
                    })
                    .child(if active {
                        div().px_2().child(folder)
                    } else {
                        div().child(
                            action_button(cx, ("open-project", index), Open(entry.root.clone()))
                                .ghost()
                                .w_full()
                                .h(px(32.))
                                .accessibility_label(format!("Open {}", entry.name))
                                .tooltip(path)
                                .disabled(!arrange)
                                .child(folder),
                        )
                    }),
            )
            .child(
                Button::new("project-menu")
                    .icon(IconName::Ellipsis)
                    .small()
                    .tab_stop(true)
                    .ghost()
                    .tooltip("Project actions")
                    .disabled(!arrange)
                    .dropdown_menu(menu.clone()),
            )
            .context_menu(menu)
    }

    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let modal = self.page != Page::Home;
        let disabled = modal || self.locked();
        column()
            .w(px(206.))
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(BORDER))
            .px_3()
            .py_4()
            .gap_1()
            .child(
                row()
                    .h(px(36.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(15.))
                    .child(img(LOGO.clone()).size(px(28.)))
                    .child("Dev Orchestrator"),
            )
            .child(self.section("PROJECTS").mt_5().mb_2().px_2())
            .child(
                column()
                    .id("projects")
                    .overflow_y_scroll()
                    .gap_1()
                    .children((0..self.projects.len()).map(|index| self.project_row(index, cx))),
            )
            .child(
                action_button(cx, "Add project", Show(Page::Add))
                    .ghost()
                    .w_full()
                    .h(px(32.))
                    .accessibility_label("Add project")
                    .child(
                        self.launch_row(IconName::Plus, "Add project", "Ctrl+O".into())
                            .text_sm(),
                    )
                    .disabled(disabled),
            )
            .child(div().flex_1())
            .child(div().h(px(1.)).bg(rgb(BORDER)).mb_2())
            .child(
                action_button(cx, "Settings", Show(Page::Settings))
                    .ghost()
                    .w_full()
                    .h(px(32.))
                    .accessibility_label("Settings")
                    .child(
                        self.launch_row(IconName::Settings, "Settings", "Ctrl+,".into())
                            .text_sm(),
                    )
                    .disabled(modal || self.pending.is_some()),
            )
    }
}
