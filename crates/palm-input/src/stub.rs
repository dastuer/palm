//! Fallback stub backend for unsupported platforms or headless tests.

use palm_protocol::{ButtonAction, MediaAction, ModifierState, MouseBtn, ScrollPhase};

use crate::{InputBackend, Key};

pub struct StubBackend {
    trusted: bool,
}

impl StubBackend {
    #[allow(dead_code)]
    pub fn new(trusted: bool) -> Self {
        Self { trusted }
    }
}

impl Default for StubBackend {
    fn default() -> Self {
        Self { trusted: true }
    }
}

impl InputBackend for StubBackend {
    fn move_rel(&mut self, _dx: f64, _dy: f64) -> anyhow::Result<()> {
        Ok(())
    }
    fn scroll(
        &mut self,
        _phase: ScrollPhase,
        _dx: f64,
        _dy: f64,
        _natural: bool,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    fn button(&mut self, _btn: MouseBtn, _action: ButtonAction, _count: u8) -> anyhow::Result<()> {
        Ok(())
    }
    fn pinch(&mut self, _phase: ScrollPhase, _delta_permille: i16) -> anyhow::Result<()> {
        Ok(())
    }
    fn gesture(&mut self, _action: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn set_modifiers(&mut self, _mods: ModifierState) -> anyhow::Result<()> {
        Ok(())
    }
    fn key(&mut self, _key: Key, _down: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn text(&mut self, _s: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn media(&mut self, _action: MediaAction) -> anyhow::Result<()> {
        Ok(())
    }
    fn release_all(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
    fn clipboard_get(&self) -> anyhow::Result<String> {
        Ok(String::new())
    }
    fn clipboard_set(&mut self, _text: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn trusted(&self) -> bool {
        self.trusted
    }
}
