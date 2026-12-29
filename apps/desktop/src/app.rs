use crate::console::Console;
use crate::form::{FieldAction, ProjectForm};
use crate::updates::Updates;
use gpui_kit::{
    base::input::{Diagnostic, DiagnosticSeverity, RopeExt},
    component::{
        ResizableState,
        input::{EditorState, InputEvent, InputState},
    },
    *,
};
use orchestrator_app::{
    Client, Dashboard, Request, Response,
    projects::{Entry, ProjectChange, StartupPage},
};
use orchestrator_core::{Action, State, Transition, error::Error};
use std::{path::PathBuf, time::Duration};

#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub action: Action,
    pub target: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Home,
    Add,
    Review(Option<Launch>),
    Remove(usize),
    Settings,
    Editor,
    Stop,
    Exit,
}

#[derive(Clone)]
pub enum Intent {
    Show(Page),
    Choose(bool),
    Open(PathBuf),
    Arrange(PathBuf, ProjectChange),
    Remove(usize),
    Edit,
    ToggleEditor,
    AddService,
    EditService(usize),
    ChangeField(FieldAction),
    CancelService,
    ApplyService,
    Validate,
    Save,
    Approve(Option<Launch>),
    Control(Action, Option<String>),
    Quit,
    Logs(Option<String>),
    Filter(Option<orchestrator_core::Stream>),
    Pause,
    Follow,
    Copy,
    CopyAddress(String),
    Clear,
    Select(u64),
    Search,
    Compact,
    SetStartupPage(StartupPage),
    CheckUpdates,
    DownloadUpdate,
    InstallUpdate,
    DiscardUpdate,
    Dismiss,
}

pub struct Workspace {
    pub ui_font: &'static str,
    pub mono_font: &'static str,
    pub client: Client,
    pub projects: Vec<Entry>,
    pub dashboard: Option<Dashboard>,
    pub states: Vec<State>,
    pub trusted: bool,
    pub page: Page,
    pub pending: Option<&'static str>,
    pub stop_all_total: Option<usize>,
    pub problem: Option<String>,
    pub notice: String,
    pub editor: Entity<EditorState>,
    pub form: Option<ProjectForm>,
    candidate: Option<String>,
    add_on_open: bool,
    pub editing: PathBuf,
    analysis: Option<Task<()>>,
    editor_subscription: Option<Subscription>,
    pub search: Entity<InputState>,
    pub console: Console,
    pub split: Entity<ResizableState>,
    pub compact: bool,
    pub startup_page: StartupPage,
    pub updates: Updates,
    pub focus: FocusHandle,
    pub confirmation_focus: FocusHandle,
    pub previous: Page,
}

impl Workspace {
    pub fn handle(&mut self, intent: Intent, window: &mut Window, cx: &mut Context<Self>) {
        use Intent::*;
        match intent {
            Show(page) => {
                if self.pending.is_some() {
                    return;
                }
                if self.page == Page::Editor && page == Page::Home {
                    self.close_editor(window, cx);
                }
                self.page = page;
                self.notice.clear();
                self.problem = None;
                if self.page == Page::Stop {
                    self.confirmation_focus.focus(window, cx);
                } else {
                    self.focus.focus(window, cx);
                }
            }
            Choose(create) => {
                if !self.locked() {
                    self.choose(create, cx)
                }
            }
            Open(path) => self.submit(Request::Open(path), "Opening"),
            Arrange(path, change) => {
                if self.page == Page::Home {
                    self.submit(Request::Arrange(path, change), "Updating projects");
                }
            }
            Remove(index) => self.submit(
                Request::Remove(self.projects[index].root.clone()),
                "Removing",
            ),
            Edit | AddService if self.page == Page::Home => {
                if !self.locked() {
                    self.add_on_open = matches!(intent, AddService);
                    self.submit(Request::Edit, "Opening editor");
                }
            }
            Edit => return,
            ToggleEditor | AddService | EditService(_) | ChangeField(_) | CancelService
            | ApplyService | Validate | Save => {
                if self.page == Page::Editor && self.pending.is_none() {
                    self.problem = None;
                    self.notice.clear();
                    if let Err(error) = self.edit_configuration(intent, window, cx) {
                        self.error(error);
                    }
                }
            }
            Approve(launch) => {
                if let Some(board) = &self.dashboard
                    && matches!(self.page, Page::Review(_))
                    && self.pending.is_none()
                    && !self.trusted
                {
                    self.page = Page::Review(launch);
                    self.submit(
                        Request::Control(board.session, Action::Trust, None),
                        "Saving trust",
                    );
                }
            }
            Control(action, target) => {
                if let Some(board) = &self.dashboard {
                    if !self.trusted && matches!(action, Action::Start | Action::Restart) {
                        self.page = Page::Review(Some(Launch { action, target }));
                    } else {
                        let label = match action {
                            Action::Start => "Starting",
                            Action::Stop if target.is_none() => {
                                self.page = Page::Home;
                                self.focus.focus(window, cx);
                                "Stopping all services"
                            }
                            Action::Stop => "Stopping",
                            Action::Restart => "Restarting",
                            Action::Trust => "Confirming",
                        };
                        self.submit(Request::Control(board.session, action, target), label);
                    }
                }
            }
            Quit => {
                if self.page == Page::Exit && self.pending.is_none() {
                    self.submit(Request::Shutdown, "Closing");
                    if self.pending.is_some() {
                        self.page = Page::Home;
                        self.focus.focus(window, cx);
                    }
                }
            }
            Logs(service) => {
                self.console.service = service;
                self.console.selected.clear();
                self.console.scroll.scroll_to_bottom();
            }
            Filter(stream) => {
                self.console.stream = stream;
                self.console.selected.clear();
                self.console.scroll.scroll_to_bottom();
            }
            Pause => self.console.paused = !self.console.paused,
            Follow => {
                self.console.follow = !self.console.follow;
                if self.console.follow {
                    self.console.scroll.scroll_to_bottom();
                }
            }
            Copy => {
                let text = self.console.copy(&self.search.read(cx).value());
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.notice = "Copied output".into();
                }
            }
            CopyAddress(address) => {
                self.notice = format!("Copied {address}");
                cx.write_to_clipboard(ClipboardItem::new_string(address));
            }
            Clear => self.console.clear(),
            Select(seq) => {
                if !self.console.selected.insert(seq) {
                    self.console.selected.remove(&seq);
                }
            }
            Search => self.search.update(cx, |input, cx| input.focus(window, cx)),
            Compact => self.compact = !self.compact,
            SetStartupPage(page) => {
                if self.page == Page::Settings && self.startup_page != page {
                    self.submit(Request::SetStartupPage(page), "Saving startup preference");
                }
            }
            CheckUpdates | DownloadUpdate | InstallUpdate | DiscardUpdate => {
                self.update_app(intent, cx)
            }
            Dismiss => self.problem = None,
        }
        cx.notify();
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let welcome = self.dashboard.is_none() && self.pending.is_none();
        let intent = match (stroke.modifiers.control, stroke.key.as_str(), &self.page) {
            (true, "o", Page::Home) if welcome => Intent::Choose(false),
            (true, "n", Page::Home) if welcome => Intent::Choose(true),
            (true, ",", Page::Home) => Intent::Show(Page::Settings),
            (true, key, Page::Home) if welcome && matches!(key.as_bytes(), [b'1'..=b'9']) => {
                let index = usize::from(key.as_bytes()[0] - b'1');
                let Some(entry) = self.projects.get(index) else {
                    return;
                };
                Intent::Open(entry.root.clone())
            }
            (true, "o", Page::Home) if !self.locked() => Intent::Show(Page::Add),
            (true, "s", Page::Editor) if self.editing_service() => Intent::ApplyService,
            (true, "s", Page::Editor) => Intent::Save,
            (true, "f", Page::Home) if self.dashboard.is_some() => Intent::Search,
            (false, "escape", Page::Exit) => Intent::Show(self.previous.clone()),
            (false, "escape", Page::Editor) if self.editing_service() => Intent::CancelService,
            (false, "escape", Page::Editor) => return,
            (false, "escape", _) => Intent::Show(Page::Home),
            _ => return,
        };
        self.handle(intent, window, cx);
        cx.stop_propagation();
    }

    pub fn new(client: Client, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search output  Ctrl+F"));
        cx.subscribe(&search, |view, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                view.console.selected.clear();
                cx.notify();
            }
        })
        .detach();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("toml")
                .line_number(true)
        });
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |view, cx| {
                if view.pending == Some("Closing") || matches!(view.updates, Updates::Installing) {
                    return false;
                }
                if view.page == Page::Exit {
                    return false;
                }
                if view.active() || view.pending.is_some() || view.page == Page::Editor {
                    view.previous = view.page.clone();
                    view.page = Page::Exit;
                    view.confirmation_focus.focus(window, cx);
                    cx.notify();
                    false
                } else {
                    true
                }
            })
            .unwrap_or(true)
        });
        cx.spawn_in(window, async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                if weak
                    .update_in(cx, |view, window, cx| view.poll(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let fonts = cx.text_system().all_font_names();
        let available = |name: &&str| fonts.iter().any(|family| family == *name);
        Self {
            ui_font: ["Segoe UI Variable Text", "Segoe UI Variable"]
                .into_iter()
                .find(available)
                .unwrap_or("Segoe UI"),
            mono_font: ["Cascadia Mono", "JetBrains Mono"]
                .into_iter()
                .find(available)
                .unwrap_or("Consolas"),
            client,
            projects: vec![],
            dashboard: None,
            states: vec![],
            trusted: false,
            page: Page::Home,
            pending: Some("Loading"),
            stop_all_total: None,
            problem: None,
            notice: String::new(),
            editor,
            form: None,
            candidate: None,
            add_on_open: false,
            editing: PathBuf::new(),
            analysis: None,
            editor_subscription: None,
            search,
            console: Console::default(),
            split: cx.new(|_| ResizableState::default()),
            compact: false,
            startup_page: StartupPage::default(),
            updates: Updates::Idle,
            focus,
            confirmation_focus: cx.focus_handle(),
            previous: Page::Home,
        }
    }

    pub fn active(&self) -> bool {
        self.states.iter().any(|state| state.pid.is_some())
    }
    pub fn stop_progress(&self) -> Option<String> {
        let total = self.stop_all_total?;
        let remaining = self
            .states
            .iter()
            .filter(|state| state.pid.is_some())
            .count();
        let label = if self.pending == Some("Closing") {
            "Closing"
        } else {
            "Stopping services"
        };
        Some(format!("{label} · {remaining} of {total} remaining"))
    }
    pub fn locked(&self) -> bool {
        self.active() || self.pending.is_some()
    }
    fn error(&mut self, error: Error) {
        self.problem = Some(error.message);
    }
    fn submit(&mut self, request: Request, label: &'static str) {
        if self.pending.is_some() {
            return;
        }
        self.problem = None;
        self.notice.clear();
        let stop_all = matches!(request, Request::Control(_, Action::Stop, None))
            || (matches!(request, Request::Shutdown) && self.active());
        match self.client.submit(request) {
            Ok(()) => {
                self.pending = Some(label);
                self.stop_all_total = stop_all.then(|| {
                    self.states
                        .iter()
                        .filter(|state| state.pid.is_some())
                        .count()
                });
            }
            Err(error) => self.error(error),
        }
    }

    fn transition(&mut self, event: Transition) {
        if let Some(board) = &self.dashboard
            && board.session == event.session
            && let Some(service) = board.services.get(event.index)
            && let Some(state) = self.states.get_mut(event.index)
        {
            *state = event.state;
            if let Some(error) = &state.error {
                self.problem = Some(format!("Service '{}': {}", service.id, error.message));
            }
        }
    }

    fn editing_service(&self) -> bool {
        self.form
            .as_ref()
            .is_some_and(|form| form.service.is_some())
    }

    fn edit_configuration(
        &mut self,
        intent: Intent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Error> {
        use Intent::*;
        match intent {
            ToggleEditor => {
                if let Some(form) = &self.form {
                    let text = form.document.render(&form.name.read(cx).value(), None)?;
                    self.editor.update(cx, |input, cx| {
                        input.set_value(text, window, cx);
                        input.focus(window, cx);
                    });
                    self.form = None;
                    self.analyze_editor(Duration::ZERO, cx);
                } else {
                    self.form = Some(ProjectForm::new(&self.editor.read(cx).value(), window, cx)?);
                    self.analysis = None;
                    self.focus.focus(window, cx);
                }
            }
            AddService | EditService(_) => {
                if let Some(form) = &mut self.form {
                    let index = if let EditService(index) = intent {
                        Some(index)
                    } else {
                        None
                    };
                    form.edit(index, window, cx)?;
                }
            }
            ChangeField(action) => {
                if let Some(fields) = self.form.as_mut().and_then(|form| form.service.as_mut()) {
                    fields.change(action, window, cx);
                }
            }
            CancelService => {
                if let Some(form) = &mut self.form {
                    form.service = None;
                }
                self.focus.focus(window, cx);
            }
            Validate | Save | ApplyService => {
                let text = match &self.form {
                    Some(form) => form.render(cx)?,
                    None => self.editor.read(cx).value().to_string(),
                };
                if matches!(intent, Save) {
                    self.submit(Request::Save(text), "Saving");
                } else {
                    if matches!(intent, ApplyService) {
                        self.candidate = Some(text.clone());
                    }
                    self.submit(Request::Validate(text), "Validating");
                    if self.pending.is_none() {
                        self.candidate = None;
                    }
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        self.candidate = None;
        self.analysis = None;
        self.editor_subscription = None;
        self.editor = cx.new(|cx| EditorState::new(window, cx));
    }

    fn analyze_editor(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let editor = self.editor.clone();
        let root = self.editing.clone();
        let snapshot = editor.read(cx).text().clone();
        self.analysis = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(delay).await;
            let (snapshot, issues) = cx
                .background_spawn(async move {
                    let issues = orchestrator_core::config::analyze(root, &snapshot.to_string());
                    (snapshot, issues)
                })
                .await;
            let _ = weak.update(cx, |view, cx| {
                if view.editor != editor || editor.read(cx).text() != &snapshot {
                    return;
                }
                editor.update(cx, |input, cx| {
                    if let Some(set) = input.diagnostics_mut() {
                        set.reset(&snapshot);
                        for issue in issues {
                            let start = snapshot.offset_to_position(issue.range.start);
                            let end = snapshot.offset_to_position(issue.range.end);
                            set.push(
                                Diagnostic::new(start..end, issue.message)
                                    .with_severity(DiagnosticSeverity::Error),
                            );
                        }
                    }
                    cx.notify();
                });
                cx.notify();
            });
        }));
    }

    fn set_dashboard(&mut self, board: Dashboard) {
        self.states = vec![State::default(); board.services.len()];
        self.trusted = board.project.trusted();
        self.dashboard = Some(board);
        self.console = Console::default();
    }

    pub fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut dirty = self.updates.refresh_progress() && self.page == Page::Settings;
        while let Ok(reply) = self.client.replies.try_recv() {
            dirty = true;
            self.pending = None;
            self.stop_all_total = None;
            match reply {
                Err(error) => {
                    self.candidate = None;
                    self.add_on_open = false;
                    if self.page == Page::Editor && self.form.is_none() {
                        self.analyze_editor(Duration::ZERO, cx);
                    }
                    self.error(error);
                }
                Ok(Response::Loaded {
                    projects,
                    startup_page,
                    restored,
                }) => {
                    self.projects = projects;
                    self.startup_page = startup_page;
                    match restored {
                        Ok(Some(board)) => self.set_dashboard(board),
                        Ok(None) => {}
                        Err(error) => {
                            self.problem = Some(format!(
                                "Could not reopen the last project. {}",
                                error.message
                            ));
                        }
                    }
                }
                Ok(Response::StartupPageSaved(page)) => self.startup_page = page,
                Ok(Response::Projects(entries)) => {
                    if let Some(board) = &mut self.dashboard
                        && let Some(active) = entries
                            .iter()
                            .find(|entry| entry.root == board.project.root)
                    {
                        board.project.pinned = active.pinned;
                    }
                    self.projects = entries;
                }
                Ok(Response::Removed(entries, clear)) => {
                    self.projects = entries;
                    self.page = Page::Home;
                    if clear {
                        self.dashboard = None;
                        self.states.clear();
                        self.console = Console::default();
                        self.trusted = false;
                    }
                }
                Ok(Response::Opened(board, entries)) => {
                    let newly_saved = self.page == Page::Editor
                        && !board.project.trusted()
                        && !self
                            .projects
                            .iter()
                            .any(|entry| entry.root == board.project.root);
                    self.projects = entries;
                    self.set_dashboard(board);
                    self.search
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    self.close_editor(window, cx);
                    self.page = if newly_saved {
                        Page::Review(None)
                    } else {
                        Page::Home
                    };
                    self.focus.focus(window, cx);
                }
                Ok(Response::Editor(path, text, issue)) => {
                    self.form = None;
                    let add = std::mem::take(&mut self.add_on_open);
                    if issue.is_none() {
                        match ProjectForm::new(&text, window, cx) {
                            Ok(form) => self.form = Some(form),
                            Err(error) => self.error(error),
                        }
                    }
                    self.editor = cx.new(|cx| {
                        EditorState::new(window, cx)
                            .language("toml")
                            .line_number(true)
                            .default_value(text)
                    });
                    self.editing = path;
                    self.page = Page::Editor;
                    if let Some(form) = &mut self.form {
                        if add {
                            if let Err(error) = form.edit(None, window, cx) {
                                self.error(error);
                            }
                        } else {
                            self.focus.focus(window, cx);
                        }
                    } else {
                        self.editor.update(cx, |input, cx| input.focus(window, cx));
                        self.analyze_editor(Duration::ZERO, cx);
                    }
                    self.editor_subscription = Some(cx.subscribe(
                        &self.editor,
                        |view, editor, event: &InputEvent, cx| {
                            if matches!(event, InputEvent::Change) && view.editor == editor {
                                view.notice.clear();
                                view.problem = None;
                                view.analyze_editor(Duration::from_millis(250), cx);
                                cx.notify();
                            }
                        },
                    ));
                    if let Some(error) = issue {
                        self.error(error);
                    }
                }
                Ok(Response::Valid) => {
                    if let Some(text) = self.candidate.take() {
                        match ProjectForm::new(&text, window, cx) {
                            Ok(form) => {
                                self.form = Some(form);
                                self.notice =
                                    "Service updated in draft. Save to write changes.".into();
                                self.focus.focus(window, cx);
                            }
                            Err(error) => self.error(error),
                        }
                        continue;
                    }
                    self.analysis = None;
                    self.editor.update(cx, |input, cx| {
                        if let Some(set) = input.diagnostics_mut() {
                            set.clear();
                        }
                        input.clear_diagnostic_popover(cx);
                        cx.notify();
                    });
                    self.notice = "Valid configuration".into();
                }
                Ok(Response::Controlled(action)) => {
                    if action == Action::Trust {
                        self.trusted = true;
                    }
                    if self.page != Page::Exit {
                        let previous = std::mem::replace(&mut self.page, Page::Home);
                        if action == Action::Trust {
                            self.focus.focus(window, cx);
                            if let Page::Review(Some(launch)) = previous {
                                self.handle(
                                    Intent::Control(launch.action, launch.target),
                                    window,
                                    cx,
                                );
                            }
                        }
                    }
                }
                Ok(Response::Closed) => {
                    window.remove_window();
                    return;
                }
            }
        }
        while let Ok(change) = self.client.changes.try_recv() {
            self.transition(change);
            dirty = true;
        }
        if !self.console.paused {
            for output in self.client.output.try_iter().take(2) {
                if self
                    .dashboard
                    .as_ref()
                    .is_some_and(|board| board.session == output.session)
                {
                    self.console.append(output);
                    dirty = true;
                }
            }
        }
        if dirty {
            cx.notify();
        }
    }

    fn choose(&mut self, create: bool, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select project directory".into()),
        });
        self.pending = Some("Choosing project");
        cx.spawn(async move |weak, cx| {
            let paths = prompt.await;
            let _ = weak.update(cx, |view, cx| {
                view.pending = None;
                match paths {
                    Ok(Ok(Some(mut paths))) => {
                        if let Some(path) = paths.pop() {
                            view.submit(
                                if create {
                                    Request::Create(path)
                                } else {
                                    Request::Open(path)
                                },
                                "Opening",
                            );
                        }
                    }
                    Ok(Ok(None)) => (),
                    _ => view.problem = Some("Unable to open folder picker.".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
