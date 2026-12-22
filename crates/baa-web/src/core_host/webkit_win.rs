//! There is no WebKit on Windows: every page is Chrome's.

use super::{native, Snapshot};
use crate::{ClearData, ProfileId};

/// Never made.
pub(super) enum Store {}

/// Never made.
pub(super) enum View {}

#[derive(Default)]
pub(super) struct Engine;

impl Engine {
    pub(super) fn set_prefs(&self, _web: &baa_model::WebPrefs) {}

    pub(super) fn uses(&self, _url: &str) -> bool {
        false
    }

    pub(super) fn store(&self, _profile: ProfileId) -> Option<Store> {
        None
    }

    pub(super) fn forget(&self, _profile: ProfileId) {}

    pub(super) fn clear(&self, _profile: ProfileId, _since: Option<std::time::SystemTime>, _what: ClearData) {}
}

impl View {
    pub(super) fn new(store: &Store) -> Self {
        match *store {}
    }

    pub(super) fn as_ptr(&self) -> *mut native::View {
        match *self {}
    }

    pub(super) fn load(&self, _url: &str) {
        match *self {}
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        match *self {}
    }

    pub(super) fn reload(&self, _bypass_cache: bool) {
        match *self {}
    }

    pub(super) fn stop(&self) {
        match *self {}
    }

    pub(super) fn go_to_offset(&self, _offset: i32) {
        match *self {}
    }

    pub(super) fn history(&self) -> (Vec<(String, String)>, usize) {
        match *self {}
    }

    pub(super) fn eval(&self, _script: &str) {
        match *self {}
    }

    pub(super) fn set_zoom(&self, _level: f64) {
        match *self {}
    }

    pub(super) fn focus(&self) {
        match *self {}
    }
}
