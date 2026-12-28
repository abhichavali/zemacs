//! Where there is no player: every platform but macOS. See the crate's header.

use std::path::Path;
use std::sync::Arc;

use crate::{Frame, Planes, State};

/// Never made: [`Player::open`] is the only way to one.
pub enum Player {}

pub enum Pixels {}

impl Pixels {
    pub fn with_planes<T>(&self, _height: usize, _f: impl FnOnce(Planes) -> T) -> Option<T> {
        match *self {}
    }
}

impl Player {
    pub fn open(_path: &Path) -> Result<Self, String> {
        Err("video plays on macOS only".into())
    }
    pub fn state(&self) -> State {
        match *self {}
    }
    pub fn why(&self) -> String {
        match *self {}
    }
    pub fn rate(&self, _rate: f32, _watched: bool) {
        match *self {}
    }
    pub fn seek(&self, _ms: u64) {
        match *self {}
    }
    pub fn sound(&self, _percent: u32, _muted: bool) {
        match *self {}
    }
    pub fn look(&self) {
        match *self {}
    }
    pub fn frame(&self) -> Option<Arc<Frame>> {
        match *self {}
    }
}

pub fn pump() {}
