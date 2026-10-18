//! Ядро rgost: единицы измерения, профиль оформления, IR документа и нумерация.

pub mod chars;
pub mod date;
pub mod diag;
pub mod dump;
pub mod ir;
pub mod metadata;
pub mod numbering;
pub mod output;
pub mod profile;
pub mod typography;
pub mod units;

pub use profile::{Profile, ProfileError};
pub use units::{Mm, Pt};
