// SPDX-License-Identifier: Apache-2.0
//! `hello` — the reference plugin, kept forever. It contributes nothing but proves that a plugin
//! with no contributions boots and is listed in `/v1/meta`, and that deleting it still builds.

use ever_pay_plugin_api::{Manifest, Plugin, Registrar};

/// The reference plugin.
#[derive(Debug, Default, Clone, Copy)]
pub struct Hello;

impl Plugin for Hello {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "hello",
            version: env!("CARGO_PKG_VERSION"),
            description: "The reference plugin: contributes nothing, kept forever",
        }
    }
    fn register(&self, _r: &mut dyn Registrar) -> Result<(), String> {
        Ok(())
    }
}
