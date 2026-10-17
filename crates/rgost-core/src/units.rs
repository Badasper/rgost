//! Типобезопасные единицы длины.
//!
//! Стандарт задаёт размеры то в миллиметрах (поля, отступы), то в пунктах
//! (кегль). Обёртки-newtype не дают сложить миллиметры с пунктами без явного
//! преобразования.

use std::fmt;
use std::ops::{Add, Mul, Sub};

use serde::{Deserialize, Serialize};

/// Миллиметров в одном типографском пункте (1 pt = 1/72 дюйма).
const MM_PER_PT: f64 = 25.4 / 72.0;

/// Длина в миллиметрах.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Mm(pub f64);

/// Длина в типографских пунктах.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Pt(pub f64);

impl From<Pt> for Mm {
    fn from(pt: Pt) -> Self {
        Mm(pt.0 * MM_PER_PT)
    }
}

impl From<Mm> for Pt {
    fn from(mm: Mm) -> Self {
        Pt(mm.0 / MM_PER_PT)
    }
}

/// Арифметика внутри одной единицы: `Mm + Mm`, `Mm - Mm`, `Mm * f64`.
macro_rules! impl_length_ops {
    ($t:ident, $suffix:literal) => {
        impl Add for $t {
            type Output = $t;
            fn add(self, rhs: $t) -> $t {
                $t(self.0 + rhs.0)
            }
        }

        impl Sub for $t {
            type Output = $t;
            fn sub(self, rhs: $t) -> $t {
                $t(self.0 - rhs.0)
            }
        }

        impl Mul<f64> for $t {
            type Output = $t;
            fn mul(self, rhs: f64) -> $t {
                $t(self.0 * rhs)
            }
        }

        impl fmt::Display for $t {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{} {}", self.0, $suffix)
            }
        }
    };
}

impl_length_ops!(Mm, "мм");
impl_length_ops!(Pt, "пт");

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn pt_to_mm() {
        // 72 pt = 1 дюйм = 25,4 мм
        assert!(approx(Mm::from(Pt(72.0)).0, 25.4));
    }

    #[test]
    fn mm_pt_roundtrip() {
        let mm = Mm(12.5);
        assert!(approx(Mm::from(Pt::from(mm)).0, mm.0));
    }

    #[test]
    fn arithmetic_and_display() {
        assert_eq!(Mm(20.0) - Mm(5.0), Mm(15.0));
        assert_eq!(Pt(12.0) * 2.0, Pt(24.0));
        assert_eq!(Mm(12.5).to_string(), "12.5 мм");
    }
}
