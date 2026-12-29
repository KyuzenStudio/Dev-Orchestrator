use crate::app::Workspace;
use gpui_kit::{component::input::InputState, *};
use orchestrator_core::{
    Endpoint,
    config::{FormDocument, Service},
    error::{Error, Result},
};

pub type Field = Entity<InputState>;

pub struct ProjectForm {
    pub name: Field,
    pub document: FormDocument,
    pub service: Option<ServiceForm>,
}

#[derive(Clone, Copy)]
pub enum ServiceEdit {
    Add,
    Edit(usize),
    Duplicate(usize),
}

impl ServiceEdit {
    pub fn edit_index(self) -> Option<usize> {
        match self {
            Self::Edit(index) => Some(index),
            Self::Add | Self::Duplicate(_) => None,
        }
    }
}

pub struct ServiceForm {
    pub mode: ServiceEdit,
    pub name: Field,
    pub id: Field,
    pub program: Field,
    pub directory: Field,
    pub description: Field,
    pub endpoint: Field,
    pub profiles: Field,
    pub readiness: Field,
    pub restarts: Field,
    pub task: bool,
    pub startup: Field,
    pub shutdown: Field,
    pub args: Vec<Field>,
    pub env: Vec<(Field, Field)>,
    pub dependencies: Vec<String>,
}

#[derive(Clone)]
pub enum FieldAction {
    ToggleTask,
    AddArgument,
    RemoveArgument(usize),
    AddVariable,
    RemoveVariable(usize),
    ToggleDependency(String),
}

fn input(
    value: &str,
    hint: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Field {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(hint)
            .default_value(value.to_owned())
    })
}

fn variable(
    key: &str,
    value: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> (Field, Field) {
    let key = input(key, "Variable name", window, cx);
    let value = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Value")
            .masked(true)
            .default_value(value.to_owned())
    });
    (key, value)
}

fn text(field: &Field, cx: &App) -> String {
    field.read(cx).value().to_string()
}

fn optional(field: &Field, cx: &App) -> Option<String> {
    let value = text(field, cx);
    (!value.is_empty()).then_some(value)
}

fn required(field: &Field, label: &str, cx: &App) -> Result<String> {
    let value = text(field, cx);
    if value.trim().is_empty() {
        return Err(Error::invalid(format!("{label} is required.")));
    }
    Ok(value)
}

fn timeout(field: &Field, label: &str, cx: &App) -> Result<Option<u64>> {
    optional(field, cx)
        .map(|value| {
            value
                .parse::<u64>()
                .ok()
                .filter(|ms| (1..=300_000).contains(ms))
                .ok_or_else(|| {
                    Error::invalid(format!(
                        "{label} must be a whole number from 1 to 300000 milliseconds."
                    ))
                })
        })
        .transpose()
}

impl ProjectForm {
    pub fn new(source: &str, window: &mut Window, cx: &mut Context<Workspace>) -> Result<Self> {
        let document = FormDocument::read(source)?;
        let name = input(&document.name, "Project name", window, cx);
        Ok(Self {
            document,
            name,
            service: None,
        })
    }

    pub fn edit(
        &mut self,
        mode: ServiceEdit,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<()> {
        required(&self.name, "Project name", cx)?;
        let service = match mode {
            ServiceEdit::Edit(index) => self
                .document
                .services
                .get(index)
                .ok_or_else(|| Error::state("Service not found."))?,
            ServiceEdit::Add => &Service::default(),
            ServiceEdit::Duplicate(index) => &self.document.duplicate_service(index)?,
        };
        self.prefill(mode, service.clone(), window, cx)
    }

    pub fn prefill(
        &mut self,
        mode: ServiceEdit,
        mut service: Service,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<()> {
        required(&self.name, "Project name", cx)?;
        if matches!(mode, ServiceEdit::Add) {
            let base = service.id.clone();
            let mut suffix = 2;
            while self
                .document
                .services
                .iter()
                .any(|other| other.id == service.id)
            {
                service.id = format!("{base}-{suffix}");
                suffix += 1;
            }
        }
        if [&service.name, &service.id, &service.program]
            .into_iter()
            .chain(&service.description)
            .chain(&service.readiness)
            .chain(&service.profiles)
            .chain(&service.cwd)
            .chain(&service.args)
            .chain(service.env.keys())
            .chain(service.env.values())
            .any(|value| value.contains(['\r', '\n']))
        {
            return Err(Error::invalid(
                "This service has multiline values. Use Edit TOML to preserve line breaks.",
            ));
        }
        let name = input(&service.name, "Backend API", window, cx);
        name.update(cx, |input, cx| input.focus(window, cx));
        self.service = Some(ServiceForm {
            mode,
            name,
            id: input(&service.id, "backend", window, cx),
            program: input(
                &service.program,
                "dotnet, bun or a path to an .exe",
                window,
                cx,
            ),
            directory: input(
                service.cwd.as_deref().unwrap_or_default(),
                "Project folder (default)",
                window,
                cx,
            ),
            description: input(
                service.description.as_deref().unwrap_or_default(),
                "What does this service do?",
                window,
                cx,
            ),
            endpoint: input(
                &service
                    .endpoint
                    .clone()
                    .map(String::from)
                    .unwrap_or_default(),
                "http://localhost:3000",
                window,
                cx,
            ),
            task: service.task,
            profiles: input(
                &service.profiles.join(", "),
                "Full stack, Backend only",
                window,
                cx,
            ),
            readiness: input(
                service.readiness.as_deref().unwrap_or_default(),
                "http://localhost:3000/health, tcp://localhost:6379 or log:Listening",
                window,
                cx,
            ),
            restarts: input(
                &service.restart_limit.to_string(),
                "0 (disabled)",
                window,
                cx,
            ),
            startup: input(
                &service
                    .startup_timeout_ms
                    .map(|ms| ms.to_string())
                    .unwrap_or_default(),
                "10000",
                window,
                cx,
            ),
            shutdown: input(
                &service
                    .shutdown_timeout_ms
                    .map(|ms| ms.to_string())
                    .unwrap_or_default(),
                "5000",
                window,
                cx,
            ),
            args: service
                .args
                .iter()
                .map(|arg| input(arg, "Argument", window, cx))
                .collect(),
            env: service
                .env
                .iter()
                .map(|(key, value)| variable(key, value, window, cx))
                .collect(),
            dependencies: service.depends_on.clone(),
        });
        Ok(())
    }

    pub fn render(&self, cx: &App) -> Result<String> {
        let name = required(&self.name, "Project name", cx)?;
        if let Some(fields) = &self.service {
            let service = fields.read(cx)?;
            self.document
                .render(&name, Some((fields.mode.edit_index(), &service)))
        } else if self.document.services.is_empty() {
            Err(Error::invalid(
                "Click Add Service to configure at least one service before saving.",
            ))
        } else {
            self.document.render(&name, None)
        }
    }
}

impl ServiceForm {
    pub fn change(
        &mut self,
        action: FieldAction,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        match action {
            FieldAction::ToggleTask => self.task = !self.task,
            FieldAction::AddArgument => {
                let field = input("", "Argument", window, cx);
                field.update(cx, |input, cx| input.focus(window, cx));
                self.args.push(field);
            }
            FieldAction::RemoveArgument(index) => {
                self.args.remove(index);
            }
            FieldAction::AddVariable => {
                let pair = variable("", "", window, cx);
                pair.0.update(cx, |input, cx| input.focus(window, cx));
                self.env.push(pair);
            }
            FieldAction::RemoveVariable(index) => {
                self.env.remove(index);
            }
            FieldAction::ToggleDependency(id) => {
                if self.dependencies.contains(&id) {
                    self.dependencies.retain(|item| item != &id);
                } else {
                    self.dependencies.push(id);
                }
            }
        }
    }

    fn read(&self, cx: &App) -> Result<Service> {
        let mut service = Service {
            name: required(&self.name, "Service name", cx)?,
            id: required(&self.id, "Service ID", cx)?,
            program: required(&self.program, "Program", cx)?,
            description: optional(&self.description, cx),
            cwd: optional(&self.directory, cx),
            args: self.args.iter().map(|field| text(field, cx)).collect(),
            task: self.task,
            profiles: optional(&self.profiles, cx)
                .map(|profiles| {
                    profiles
                        .split(',')
                        .map(|name| name.trim().to_owned())
                        .collect()
                })
                .unwrap_or_default(),
            readiness: optional(&self.readiness, cx),
            restart_limit: optional(&self.restarts, cx)
                .map(|count| {
                    count
                        .parse()
                        .map_err(|_| Error::invalid("Choose 0–10 restart attempts."))
                })
                .transpose()?
                .unwrap_or_default(),
            depends_on: self.dependencies.clone(),
            endpoint: optional(&self.endpoint, cx)
                .map(|value| {
                    Endpoint::parse(&value).ok_or_else(|| Error::invalid(Endpoint::INVALID))
                })
                .transpose()?,
            startup_timeout_ms: timeout(&self.startup, "Startup timeout", cx)?,
            shutdown_timeout_ms: timeout(&self.shutdown, "Shutdown timeout", cx)?,
            ..Default::default()
        };
        for (key, value) in &self.env {
            if service
                .env
                .insert(required(key, "Variable name", cx)?, text(value, cx))
                .is_some()
            {
                return Err(Error::invalid(
                    "Use a different name for each environment variable.",
                ));
            }
        }
        Ok(service)
    }
}
