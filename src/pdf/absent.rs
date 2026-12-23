//! Where a file cannot be read safely, no PDF is ever open.

use super::{Entry, Link, Text};
use crate::archive::BookError;
use crate::picture::PageError;
use std::convert::Infallible;
use std::fs::File;
use std::ops::Range;

#[derive(Debug, Clone)]
pub struct Pdf(Infallible);

impl Pdf {
    pub fn open(_: File, _: &str) -> Result<Self, BookError> {
        Err(BookError::LinuxOnly)
    }

    pub fn page_count(&self) -> usize {
        match self.0 {}
    }

    pub fn size(&self, _: usize) -> (f32, f32) {
        match self.0 {}
    }

    pub fn mark(&self, _: usize) -> (u32, u64) {
        match self.0 {}
    }

    pub fn contents(&self) -> &[Entry] {
        match self.0 {}
    }

    pub fn is_locked(&self) -> bool {
        match self.0 {}
    }

    pub fn draw(&self, _: usize, _: (u32, u32), _: Range<u32>) -> Result<Vec<u8>, PageError> {
        match self.0 {}
    }

    pub fn links(&self, _: usize) -> Result<Vec<Link>, PageError> {
        match self.0 {}
    }

    pub fn words(&self, _: usize) -> Result<Text, PageError> {
        match self.0 {}
    }

    pub fn is_fragile(&self) -> bool {
        match self.0 {}
    }

    pub fn forgive(&self) {
        match self.0 {}
    }
}
