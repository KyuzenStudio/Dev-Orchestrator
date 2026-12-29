use crate::app::{Intent, Page, Workspace};
use gpui_kit::*;
use orchestrator_app::update::{self, Download, Release};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

pub enum Updates {
    Idle,
    Checking,
    Current,
    Available(Release),
    Downloading { progress: Arc<AtomicU8>, shown: u8 },
    Ready(Download),
    Installing,
    Installed(String),
    Failed(&'static str),
}

impl Updates {
    pub fn refresh_progress(&mut self) -> bool {
        if let Self::Downloading { progress, shown } = self {
            let percent = progress.load(Ordering::Relaxed);
            if percent != *shown {
                *shown = percent;
                return true;
            }
        }
        false
    }
}

impl Workspace {
    pub fn update_app(&mut self, intent: Intent, cx: &mut Context<Self>) {
        use Updates::*;
        if self.page != Page::Settings || self.pending.is_some() {
            return;
        }
        let task = match (intent, std::mem::replace(&mut self.updates, Idle)) {
            (Intent::CheckUpdates, Idle | Current | Failed(_)) => {
                self.updates = Checking;
                cx.background_spawn(async {
                    match update::check() {
                        Ok(Some(release)) => Available(release),
                        Ok(None) => Current,
                        Err(message) => Failed(message),
                    }
                })
            }
            (Intent::DownloadUpdate, Available(release)) if !cfg!(debug_assertions) => {
                let progress = Arc::new(AtomicU8::new(0));
                self.updates = Downloading {
                    progress: progress.clone(),
                    shown: 0,
                };
                cx.background_spawn(async move {
                    match release.download(|percent| progress.store(percent, Ordering::Relaxed)) {
                        Ok(download) => Ready(download),
                        Err(message) => Failed(message),
                    }
                })
            }
            (Intent::InstallUpdate, Ready(download)) if !self.any_active() => {
                self.updates = Installing;
                self.pending = Some("Installing update");
                cx.background_spawn(async move {
                    let version = download.tag().to_owned();
                    match download.install() {
                        Ok(()) => Installed(version),
                        Err(message) => Failed(message),
                    }
                })
            }
            (Intent::DiscardUpdate, Ready(_) | Available(_)) => return,
            (_, previous) => {
                self.updates = previous;
                return;
            }
        };
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |view, cx| {
                if matches!(view.updates, Installing) {
                    view.pending = None;
                }
                view.updates = result;
                cx.notify();
            });
        })
        .detach();
    }
}
