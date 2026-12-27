// SPDX-License-Identifier: Apache-2.0
//! `notify-log` — the self-host default notifier: writes each event-driven notice to the log. A mail
//! provider plugin replaces it on the fleet.

use async_trait::async_trait;
use std::sync::Arc;

use ever_pay_notify_api::{Notice, Notifier, lint};
use ever_pay_plugin_api::{Manifest, Plugin, Registrar};

/// Logs notices.
#[derive(Debug, Default, Clone, Copy)]
pub struct LogNotifier;

#[async_trait]
impl Notifier for LogNotifier {
    fn id(&self) -> &'static str {
        "log"
    }
    async fn send(&self, notice: &Notice) -> Result<(), String> {
        lint(&notice.body)?;
        tracing::info!(to = %notice.to, event = %notice.event_type, subject = %notice.subject, "notice");
        Ok(())
    }
}

/// The plugin.
#[derive(Debug, Default, Clone, Copy)]
pub struct NotifyLogPlugin;

impl Plugin for NotifyLogPlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "notify-log",
            version: env!("CARGO_PKG_VERSION"),
            description: "Event-driven notices written to the log (self-host default)",
        }
    }
    fn register(&self, r: &mut dyn Registrar) -> Result<(), String> {
        r.notifier(Arc::new(LogNotifier));
        Ok(())
    }
}
