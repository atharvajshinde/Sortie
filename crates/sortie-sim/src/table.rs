//! Piecewise-linear 1D lookup tables for aerodynamic and propulsion curves.
//!
//! Piecewise-linear interpolation is monotone (never overshoots near `CL_max`
//! or transonic drag peaks, unlike unconstrained cubic splines) and cheap in
//! the 120 Hz inner loop.

use serde::{Deserialize, Serialize};

/// A 1D table of `(x, y)` knots sorted by strictly increasing `x`.
/// Queries outside the knot range clamp to the endpoint value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Table1D {
    /// Sorted `(input, output)` knots.
    pub knots: Vec<(f64, f64)>,
}

impl Table1D {
    /// Creates a table from `(x, y)` knots.
    pub fn new(knots: Vec<(f64, f64)>) -> Self {
        Self { knots }
    }

    /// Validates that the table is non-empty, finite and strictly ascending in `x`.
    pub fn validate(&self, name: &str) -> Result<(), String> {
        if self.knots.is_empty() {
            return Err(format!("table `{name}` is empty"));
        }
        for (i, &(x, y)) in self.knots.iter().enumerate() {
            if !x.is_finite() || !y.is_finite() {
                return Err(format!("table `{name}` has non-finite value at index {i}"));
            }
            if i > 0 && x <= self.knots[i - 1].0 {
                return Err(format!(
                    "table `{name}` is not strictly increasing at index {i} ({x} <= {})",
                    self.knots[i - 1].0
                ));
            }
        }
        Ok(())
    }

    /// Evaluates the table at `x`, clamping outside `[x_min, x_max]`.
    pub fn eval(&self, x: f64) -> f64 {
        let Some(&(x0, y0)) = self.knots.first() else {
            return 0.0;
        };
        if x <= x0 || self.knots.len() == 1 {
            return y0;
        }
        let Some(&(xn, yn)) = self.knots.last() else {
            return y0;
        };
        if x >= xn {
            return yn;
        }
        // Binary search for the upper knot index.
        let idx = self.knots.partition_point(|&(kx, _)| kx < x);
        let (xa, ya) = self.knots[idx - 1];
        let (xb, yb) = self.knots[idx];
        let t = (x - xa) / (xb - xa);
        ya + (yb - ya) * t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolates_and_clamps() {
        let t = Table1D::new(vec![(0.0, 1.0), (1.0, 3.0), (3.0, 7.0)]);
        assert!(t.validate("test").is_ok());
        assert_eq!(t.eval(-5.0), 1.0);
        assert_eq!(t.eval(0.0), 1.0);
        assert!((t.eval(0.5) - 2.0).abs() < 1e-12);
        assert!((t.eval(2.0) - 5.0).abs() < 1e-12);
        assert_eq!(t.eval(10.0), 7.0);
    }

    #[test]
    fn rejects_unsorted_or_empty() {
        assert!(Table1D::new(vec![]).validate("e").is_err());
        assert!(
            Table1D::new(vec![(1.0, 0.0), (1.0, 1.0)])
                .validate("d")
                .is_err()
        );
        assert!(
            Table1D::new(vec![(2.0, 0.0), (1.0, 1.0)])
                .validate("u")
                .is_err()
        );
    }
}
