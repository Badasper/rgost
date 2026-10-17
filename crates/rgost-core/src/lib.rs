//! Ядро rgost: единицы измерения, профиль оформления, IR документа и нумерация.

pub mod diag;
pub mod dump;
pub mod ir;
pub mod metadata;
pub mod numbering;
pub mod profile;
pub mod units;

pub use profile::{Profile, ProfileError};
pub use units::{Mm, Pt};
