// Written by tools/aero/hulls.py from the models. Change the script and run it again.

use super::{Hull, HullBox, HullPoint};
use crate::gun::HitPart::{Cockpit, Engine, Fin, Fuselage, WingLeft, WingRight};

/// The jets and bombers, by the `id` in their data files.
// Some measured lengths happen to be close to pi.
#[allow(clippy::approx_constant)]
pub(super) static HULLS: [Hull; 7] = [
    Hull {
        id: "f16c",
        tail_from_m: -3.58,
        boxes: &[
            HullBox {
                part: Engine,
                centre_m: [-5.51, 0.00, 0.03],
                half_m: [1.08, 1.00, 0.70],
            },
            HullBox {
                part: Engine,
                centre_m: [-3.35, 0.00, 0.09],
                half_m: [1.08, 1.00, 0.79],
            },
            HullBox {
                part: Fuselage,
                centre_m: [-1.19, 0.00, 0.08],
                half_m: [1.08, 1.00, 0.83],
            },
            HullBox {
                part: Fuselage,
                centre_m: [0.97, 0.00, 0.08],
                half_m: [1.08, 1.00, 0.83],
            },
            HullBox {
                part: Cockpit,
                centre_m: [3.13, 0.00, 0.00],
                half_m: [1.08, 0.98, 1.12],
            },
            HullBox {
                part: Cockpit,
                centre_m: [5.29, 0.00, -0.33],
                half_m: [1.08, 0.67, 0.58],
            },
            HullBox {
                part: Cockpit,
                centre_m: [7.45, 0.00, 0.02],
                half_m: [1.08, 0.28, 0.20],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.29, -1.40, 0.17],
                half_m: [3.71, 0.40, 0.19],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.29, 1.40, 0.17],
                half_m: [3.71, 0.40, 0.19],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.15, -2.21, 0.52],
                half_m: [3.85, 0.40, 0.52],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.15, 2.21, 0.52],
                half_m: [3.85, 0.40, 0.52],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-1.11, -3.02, 0.10],
                half_m: [1.22, 0.40, 0.06],
            },
            HullBox {
                part: WingRight,
                centre_m: [-1.11, 3.02, 0.10],
                half_m: [1.22, 0.40, 0.06],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-1.44, -3.83, 0.11],
                half_m: [0.89, 0.40, 0.05],
            },
            HullBox {
                part: WingRight,
                centre_m: [-1.44, 3.83, 0.11],
                half_m: [0.89, 0.40, 0.05],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-1.29, -4.63, 0.11],
                half_m: [1.32, 0.40, 0.22],
            },
            HullBox {
                part: WingRight,
                centre_m: [-1.29, 4.63, 0.11],
                half_m: [1.32, 0.40, 0.22],
            },
            HullBox {
                part: Fin,
                centre_m: [-4.46, 0.00, -1.34],
                half_m: [1.22, 0.06, 0.59],
            },
            HullBox {
                part: Fin,
                centre_m: [-5.46, 0.00, -2.52],
                half_m: [0.82, 0.05, 0.59],
            },
        ],
        points: &[
            HullPoint {
                part: Fuselage,
                at_m: [-2.35, -0.76, 1.49],
            },
            HullPoint {
                part: Engine,
                at_m: [-3.26, 0.73, 1.40],
            },
            HullPoint {
                part: Cockpit,
                at_m: [8.51, 0.00, 0.12],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-5.89, -2.79, 0.60],
            },
            HullPoint {
                part: WingRight,
                at_m: [-2.60, 5.01, 0.35],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-2.60, -5.01, 0.35],
            },
            HullPoint {
                part: WingRight,
                at_m: [-5.89, 2.79, 0.60],
            },
            HullPoint {
                part: WingRight,
                at_m: [-0.34, 5.01, 0.30],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-0.34, -5.01, 0.30],
            },
            HullPoint {
                part: WingRight,
                at_m: [0.21, 4.87, 0.11],
            },
            HullPoint {
                part: WingRight,
                at_m: [-2.61, 5.04, -0.11],
            },
            HullPoint {
                part: Fin,
                at_m: [-6.59, 0.00, -3.04],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-2.61, -5.04, -0.11],
            },
            HullPoint {
                part: WingLeft,
                at_m: [0.20, -4.87, 0.10],
            },
            HullPoint {
                part: Fin,
                at_m: [-5.56, -0.04, -3.10],
            },
        ],
    },
    Hull {
        id: "f15c",
        tail_from_m: -4.85,
        boxes: &[
            HullBox {
                part: Engine,
                centre_m: [-6.92, 0.00, -0.05],
                half_m: [1.39, 1.89, 0.53],
            },
            HullBox {
                part: Engine,
                centre_m: [-4.14, 0.00, 0.05],
                half_m: [1.39, 1.90, 0.71],
            },
            HullBox {
                part: Fuselage,
                centre_m: [-1.36, 0.00, 0.14],
                half_m: [1.39, 1.90, 0.67],
            },
            HullBox {
                part: Fuselage,
                centre_m: [1.42, 0.00, 0.02],
                half_m: [1.39, 1.90, 0.79],
            },
            HullBox {
                part: Cockpit,
                centre_m: [4.20, 0.00, -0.17],
                half_m: [1.39, 1.56, 0.98],
            },
            HullBox {
                part: Cockpit,
                centre_m: [6.98, 0.00, -0.16],
                half_m: [1.39, 0.72, 0.97],
            },
            HullBox {
                part: Cockpit,
                centre_m: [9.77, 0.00, 0.34],
                half_m: [1.39, 0.52, 0.42],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-3.34, -2.36, -0.12],
                half_m: [4.62, 0.46, 0.28],
            },
            HullBox {
                part: WingRight,
                centre_m: [-3.34, 2.36, -0.12],
                half_m: [4.62, 0.46, 0.28],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-3.90, -3.29, -0.10],
                half_m: [4.23, 0.46, 0.24],
            },
            HullBox {
                part: WingRight,
                centre_m: [-3.90, 3.29, -0.10],
                half_m: [4.23, 0.46, 0.24],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-4.46, -4.22, -0.09],
                half_m: [3.83, 0.46, 0.20],
            },
            HullBox {
                part: WingRight,
                centre_m: [-4.46, 4.22, -0.09],
                half_m: [3.83, 0.46, 0.20],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.97, -5.15, -0.20],
                half_m: [1.40, 0.46, 0.05],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.97, 5.15, -0.20],
                half_m: [1.40, 0.46, 0.05],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-3.29, -6.08, -0.19],
                half_m: [0.78, 0.46, 0.05],
            },
            HullBox {
                part: WingRight,
                centre_m: [-3.29, 6.08, -0.19],
                half_m: [0.78, 0.46, 0.05],
            },
            HullBox {
                part: Fin,
                centre_m: [-5.84, -1.70, -1.54],
                half_m: [1.06, 0.05, 0.59],
            },
            HullBox {
                part: Fin,
                centre_m: [-5.84, 1.70, -1.54],
                half_m: [1.06, 0.05, 0.59],
            },
            HullBox {
                part: Fin,
                centre_m: [-6.25, -1.70, -2.73],
                half_m: [0.71, 0.05, 0.59],
            },
            HullBox {
                part: Fin,
                centre_m: [-6.25, 1.70, -2.73],
                half_m: [0.71, 0.05, 0.59],
            },
        ],
        points: &[
            HullPoint {
                part: Cockpit,
                at_m: [6.43, 0.00, 1.00],
            },
            HullPoint {
                part: WingRight,
                at_m: [-8.31, 4.33, 0.10],
            },
            HullPoint {
                part: Cockpit,
                at_m: [11.16, 0.00, 0.53],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-8.31, -4.33, 0.10],
            },
            HullPoint {
                part: WingRight,
                at_m: [-3.35, 6.54, -0.18],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-2.98, -6.54, -0.18],
            },
            HullPoint {
                part: Cockpit,
                at_m: [10.80, 0.30, 0.46],
            },
            HullPoint {
                part: Fin,
                at_m: [-7.06, -1.70, -3.30],
            },
            HullPoint {
                part: Cockpit,
                at_m: [10.72, -0.29, 0.40],
            },
            HullPoint {
                part: Fin,
                at_m: [-7.06, 1.70, -3.30],
            },
            HullPoint {
                part: Cockpit,
                at_m: [6.94, 0.22, -1.10],
            },
            HullPoint {
                part: Cockpit,
                at_m: [10.16, -0.06, 0.05],
            },
            HullPoint {
                part: Fin,
                at_m: [-5.70, 1.73, -3.30],
            },
            HullPoint {
                part: Fin,
                at_m: [-5.71, -1.69, -3.32],
            },
        ],
    },
    Hull {
        id: "fa18c",
        tail_from_m: -3.06,
        boxes: &[
            HullBox {
                part: Engine,
                centre_m: [-5.57, 0.00, 0.11],
                half_m: [1.22, 1.50, 0.43],
            },
            HullBox {
                part: Fuselage,
                centre_m: [-3.14, 0.00, 0.09],
                half_m: [1.22, 1.09, 0.68],
            },
            HullBox {
                part: Fuselage,
                centre_m: [-0.70, 0.00, 0.06],
                half_m: [1.22, 1.50, 0.81],
            },
            HullBox {
                part: Fuselage,
                centre_m: [1.74, 0.00, -0.14],
                half_m: [1.22, 1.38, 0.84],
            },
            HullBox {
                part: Cockpit,
                centre_m: [4.18, 0.00, -0.21],
                half_m: [1.22, 1.00, 0.94],
            },
            HullBox {
                part: Cockpit,
                centre_m: [6.61, 0.00, -0.03],
                half_m: [1.22, 0.67, 0.72],
            },
            HullBox {
                part: Cockpit,
                centre_m: [9.05, 0.00, 0.29],
                half_m: [1.22, 0.41, 0.41],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.58, -1.96, 0.03],
                half_m: [3.77, 0.46, 0.21],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.58, 1.96, 0.03],
                half_m: [3.77, 0.46, 0.21],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-3.03, -2.88, 0.05],
                half_m: [3.76, 0.46, 0.17],
            },
            HullBox {
                part: WingRight,
                centre_m: [-3.03, 2.88, 0.05],
                half_m: [3.76, 0.46, 0.17],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-1.08, -3.79, -0.01],
                half_m: [1.36, 0.46, 0.06],
            },
            HullBox {
                part: WingRight,
                centre_m: [-1.08, 3.79, -0.01],
                half_m: [1.36, 0.46, 0.06],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-1.30, -4.71, 0.03],
                half_m: [1.11, 0.46, 0.05],
            },
            HullBox {
                part: WingRight,
                centre_m: [-1.30, 4.71, 0.03],
                half_m: [1.11, 0.46, 0.05],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-1.52, -5.63, 0.08],
                half_m: [0.87, 0.46, 0.20],
            },
            HullBox {
                part: WingRight,
                centre_m: [-1.52, 5.63, 0.08],
                half_m: [0.87, 0.46, 0.20],
            },
            HullBox {
                part: Fin,
                centre_m: [-3.23, -1.27, -1.23],
                half_m: [1.11, 0.05, 0.48],
            },
            HullBox {
                part: Fin,
                centre_m: [-3.23, 1.27, -1.23],
                half_m: [1.11, 0.05, 0.48],
            },
            HullBox {
                part: Fin,
                centre_m: [-3.84, -1.60, -2.19],
                half_m: [0.76, 0.05, 0.48],
            },
            HullBox {
                part: Fin,
                centre_m: [-3.84, 1.60, -2.19],
                half_m: [0.76, 0.05, 0.48],
            },
        ],
        points: &[
            HullPoint {
                part: Cockpit,
                at_m: [9.06, -0.08, 0.70],
            },
            HullPoint {
                part: WingRight,
                at_m: [-6.79, 2.89, 0.19],
            },
            HullPoint {
                part: Cockpit,
                at_m: [9.67, 0.01, 0.62],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-2.35, -6.06, 0.33],
            },
            HullPoint {
                part: WingRight,
                at_m: [-2.35, 6.06, 0.33],
            },
            HullPoint {
                part: Cockpit,
                at_m: [10.16, -0.04, 0.47],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-6.79, -2.89, 0.19],
            },
            HullPoint {
                part: WingRight,
                at_m: [-0.09, 6.05, 0.28],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-0.09, -6.05, 0.28],
            },
            HullPoint {
                part: WingRight,
                at_m: [0.47, 5.91, 0.09],
            },
            HullPoint {
                part: WingRight,
                at_m: [-2.31, 6.09, -0.14],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-2.36, -6.08, -0.14],
            },
            HullPoint {
                part: WingLeft,
                at_m: [0.45, -5.90, 0.05],
            },
            HullPoint {
                part: Fin,
                at_m: [-4.73, 1.76, -2.66],
            },
            HullPoint {
                part: Fin,
                at_m: [-4.73, -1.76, -2.66],
            },
            HullPoint {
                part: Cockpit,
                at_m: [9.24, 0.10, -0.07],
            },
            HullPoint {
                part: Fin,
                at_m: [-3.71, -1.78, -2.65],
            },
            HullPoint {
                part: Cockpit,
                at_m: [9.71, -0.03, 0.09],
            },
            HullPoint {
                part: Fin,
                at_m: [-3.54, 1.76, -2.66],
            },
        ],
    },
    Hull {
        id: "f22a",
        tail_from_m: -3.20,
        boxes: &[
            HullBox {
                part: Engine,
                centre_m: [-6.59, 0.00, 0.00],
                half_m: [1.35, 2.10, 0.14],
            },
            HullBox {
                part: Engine,
                centre_m: [-3.88, 0.00, 0.02],
                half_m: [1.35, 2.10, 0.73],
            },
            HullBox {
                part: Fuselage,
                centre_m: [-1.18, 0.00, 0.16],
                half_m: [1.35, 2.10, 0.79],
            },
            HullBox {
                part: Fuselage,
                centre_m: [1.53, 0.00, 0.17],
                half_m: [1.35, 2.10, 0.83],
            },
            HullBox {
                part: Cockpit,
                centre_m: [4.24, 0.00, 0.07],
                half_m: [1.35, 1.99, 0.95],
            },
            HullBox {
                part: Cockpit,
                centre_m: [6.94, 0.00, -0.17],
                half_m: [1.35, 0.86, 1.07],
            },
            HullBox {
                part: Cockpit,
                centre_m: [9.65, 0.00, 0.30],
                half_m: [1.35, 0.54, 0.43],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.81, -2.57, -0.07],
                half_m: [4.82, 0.47, 0.12],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.81, 2.57, -0.07],
                half_m: [4.82, 0.47, 0.12],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-3.28, -3.50, -0.03],
                half_m: [4.46, 0.47, 0.12],
            },
            HullBox {
                part: WingRight,
                centre_m: [-3.28, 3.50, -0.03],
                half_m: [4.46, 0.47, 0.12],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-1.86, -4.44, 0.02],
                half_m: [2.21, 0.47, 0.10],
            },
            HullBox {
                part: WingRight,
                centre_m: [-1.86, 4.44, 0.02],
                half_m: [2.21, 0.47, 0.10],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.12, -5.38, 0.10],
                half_m: [1.64, 0.47, 0.08],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.12, 5.38, 0.10],
                half_m: [1.64, 0.47, 0.08],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.26, -6.31, 0.18],
                half_m: [0.95, 0.47, 0.05],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.26, 6.31, 0.18],
                half_m: [0.95, 0.47, 0.05],
            },
            HullBox {
                part: Fin,
                centre_m: [-4.26, -2.05, -1.39],
                half_m: [1.49, 0.07, 0.54],
            },
            HullBox {
                part: Fin,
                centre_m: [-4.26, 2.05, -1.39],
                half_m: [1.49, 0.07, 0.54],
            },
            HullBox {
                part: Fin,
                centre_m: [-4.21, -2.63, -2.48],
                half_m: [0.91, 0.05, 0.54],
            },
            HullBox {
                part: Fin,
                centre_m: [-4.21, 2.63, -2.48],
                half_m: [0.91, 0.05, 0.54],
            },
        ],
        points: &[
            HullPoint {
                part: Cockpit,
                at_m: [4.74, -1.19, 1.00],
            },
            HullPoint {
                part: WingRight,
                at_m: [-7.42, 4.43, -0.10],
            },
            HullPoint {
                part: Cockpit,
                at_m: [10.09, 0.00, 0.63],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-2.83, -6.78, 0.23],
            },
            HullPoint {
                part: WingRight,
                at_m: [-2.83, 6.78, 0.23],
            },
            HullPoint {
                part: Cockpit,
                at_m: [10.55, -0.05, 0.50],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-7.94, -2.94, -0.10],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-1.84, -6.78, 0.25],
            },
            HullPoint {
                part: Cockpit,
                at_m: [11.00, 0.00, 0.32],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-7.42, -4.43, -0.10],
            },
            HullPoint {
                part: WingRight,
                at_m: [-1.84, 6.78, 0.25],
            },
            HullPoint {
                part: WingRight,
                at_m: [-7.94, 2.94, -0.10],
            },
            HullPoint {
                part: Fin,
                at_m: [-4.82, -2.92, -3.02],
            },
            HullPoint {
                part: Fin,
                at_m: [-4.82, 2.92, -3.02],
            },
            HullPoint {
                part: Fin,
                at_m: [-3.57, -2.92, -3.02],
            },
            HullPoint {
                part: Cockpit,
                at_m: [7.03, 0.22, -1.18],
            },
            HullPoint {
                part: Fin,
                at_m: [-3.57, 2.92, -3.02],
            },
        ],
    },
    Hull {
        id: "f35a",
        tail_from_m: -3.59,
        boxes: &[
            HullBox {
                part: Engine,
                centre_m: [-5.85, 0.00, 0.00],
                half_m: [1.12, 1.89, 0.22],
            },
            HullBox {
                part: Engine,
                centre_m: [-3.62, 0.00, 0.14],
                half_m: [1.12, 1.90, 0.81],
            },
            HullBox {
                part: Fuselage,
                centre_m: [-1.38, 0.00, 0.20],
                half_m: [1.12, 1.90, 0.86],
            },
            HullBox {
                part: Fuselage,
                centre_m: [0.85, 0.00, 0.17],
                half_m: [1.12, 1.90, 0.86],
            },
            HullBox {
                part: Cockpit,
                centre_m: [3.08, 0.00, 0.04],
                half_m: [1.12, 1.72, 0.88],
            },
            HullBox {
                part: Cockpit,
                centre_m: [5.32, 0.00, -0.18],
                half_m: [1.12, 0.76, 0.97],
            },
            HullBox {
                part: Cockpit,
                centre_m: [7.55, 0.00, 0.21],
                half_m: [1.12, 0.50, 0.42],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.90, -2.25, 0.03],
                half_m: [3.77, 0.35, 0.25],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.90, 2.25, 0.03],
                half_m: [3.77, 0.35, 0.25],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-3.09, -2.94, -0.04],
                half_m: [3.41, 0.35, 0.18],
            },
            HullBox {
                part: WingRight,
                centre_m: [-3.09, 2.94, -0.04],
                half_m: [3.41, 0.35, 0.18],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-3.24, -3.63, -0.07],
                half_m: [3.08, 0.35, 0.14],
            },
            HullBox {
                part: WingRight,
                centre_m: [-3.24, 3.63, -0.07],
                half_m: [3.08, 0.35, 0.14],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-1.91, -4.32, -0.04],
                half_m: [1.28, 0.35, 0.06],
            },
            HullBox {
                part: WingRight,
                centre_m: [-1.91, 4.32, -0.04],
                half_m: [1.28, 0.35, 0.06],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.06, -5.01, -0.04],
                half_m: [0.96, 0.35, 0.05],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.06, 5.01, -0.04],
                half_m: [0.96, 0.35, 0.05],
            },
            HullBox {
                part: Fin,
                centre_m: [-4.60, -1.74, -1.20],
                half_m: [0.92, 0.05, 0.40],
            },
            HullBox {
                part: Fin,
                centre_m: [-4.60, 1.74, -1.20],
                half_m: [0.92, 0.05, 0.40],
            },
            HullBox {
                part: Fin,
                centre_m: [-5.16, -2.04, -2.00],
                half_m: [0.78, 0.05, 0.40],
            },
            HullBox {
                part: Fin,
                centre_m: [-5.16, 2.04, -2.00],
                half_m: [0.78, 0.05, 0.40],
            },
        ],
        points: &[
            HullPoint {
                part: Fuselage,
                at_m: [1.77, -1.12, 1.03],
            },
            HullPoint {
                part: Engine,
                at_m: [-4.29, 0.67, 0.84],
            },
            HullPoint {
                part: Cockpit,
                at_m: [7.34, 0.01, 0.76],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-2.93, -5.35, -0.03],
            },
            HullPoint {
                part: WingRight,
                at_m: [-2.93, 5.35, -0.03],
            },
            HullPoint {
                part: Engine,
                at_m: [-5.51, -0.05, 0.61],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-2.17, -5.35, 0.01],
            },
            HullPoint {
                part: WingRight,
                at_m: [-6.31, 3.65, -0.19],
            },
            HullPoint {
                part: Cockpit,
                at_m: [8.67, 0.00, 0.20],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-6.31, -3.65, -0.19],
            },
            HullPoint {
                part: WingRight,
                at_m: [-1.33, 5.35, -0.03],
            },
            HullPoint {
                part: Cockpit,
                at_m: [7.80, -0.23, 0.55],
            },
            HullPoint {
                part: Engine,
                at_m: [-6.89, 1.16, -0.04],
            },
            HullPoint {
                part: Cockpit,
                at_m: [7.77, 0.23, 0.56],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-1.33, -5.35, -0.03],
            },
            HullPoint {
                part: Engine,
                at_m: [-6.89, -1.16, -0.04],
            },
            HullPoint {
                part: Fin,
                at_m: [-6.13, 2.21, -2.40],
            },
            HullPoint {
                part: Fin,
                at_m: [-6.13, -2.21, -2.40],
            },
            HullPoint {
                part: WingRight,
                at_m: [-2.30, 5.35, -0.08],
            },
            HullPoint {
                part: Cockpit,
                at_m: [7.94, -0.16, -0.10],
            },
            HullPoint {
                part: Cockpit,
                at_m: [5.92, 0.23, -0.96],
            },
            HullPoint {
                part: Fin,
                at_m: [-4.73, 2.19, -2.40],
            },
            HullPoint {
                part: Fin,
                at_m: [-4.73, -2.19, -2.40],
            },
        ],
    },
    Hull {
        id: "tejas",
        tail_from_m: -99.00,
        boxes: &[
            HullBox {
                part: Engine,
                centre_m: [-4.44, 0.00, -0.25],
                half_m: [0.94, 0.70, 0.72],
            },
            HullBox {
                part: Engine,
                centre_m: [-2.55, 0.00, -0.14],
                half_m: [0.94, 1.05, 0.78],
            },
            HullBox {
                part: Fuselage,
                centre_m: [-0.67, 0.00, -0.09],
                half_m: [0.94, 1.05, 0.78],
            },
            HullBox {
                part: Fuselage,
                centre_m: [1.22, 0.00, -0.13],
                half_m: [0.94, 1.05, 0.79],
            },
            HullBox {
                part: Cockpit,
                centre_m: [3.11, 0.00, -0.28],
                half_m: [0.94, 0.54, 0.80],
            },
            HullBox {
                part: Cockpit,
                centre_m: [4.99, 0.00, -0.10],
                half_m: [0.94, 0.46, 0.58],
            },
            HullBox {
                part: Cockpit,
                centre_m: [6.88, 0.00, 0.09],
                half_m: [0.94, 0.18, 0.19],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-0.70, -1.36, -0.07],
                half_m: [2.86, 0.31, 0.18],
            },
            HullBox {
                part: WingRight,
                centre_m: [-0.70, 1.36, -0.07],
                half_m: [2.86, 0.31, 0.18],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-1.12, -1.97, -0.03],
                half_m: [2.38, 0.31, 0.13],
            },
            HullBox {
                part: WingRight,
                centre_m: [-1.12, 1.97, -0.03],
                half_m: [2.38, 0.31, 0.13],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-1.65, -2.58, -0.01],
                half_m: [1.81, 0.31, 0.10],
            },
            HullBox {
                part: WingRight,
                centre_m: [-1.65, 2.58, -0.01],
                half_m: [1.81, 0.31, 0.10],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.18, -3.19, 0.01],
                half_m: [1.23, 0.31, 0.08],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.18, 3.19, 0.01],
                half_m: [1.23, 0.31, 0.08],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.71, -3.80, 0.02],
                half_m: [0.65, 0.31, 0.05],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.71, 3.80, 0.02],
                half_m: [0.65, 0.31, 0.05],
            },
            HullBox {
                part: Fin,
                centre_m: [-4.02, 0.00, -1.44],
                half_m: [1.08, 0.05, 0.44],
            },
            HullBox {
                part: Fin,
                centre_m: [-4.66, 0.00, -2.31],
                half_m: [0.59, 0.05, 0.44],
            },
        ],
        points: &[
            HullPoint {
                part: Fuselage,
                at_m: [2.41, -0.83, 0.55],
            },
            HullPoint {
                part: Engine,
                at_m: [-4.33, 0.05, 0.48],
            },
            HullPoint {
                part: Cockpit,
                at_m: [7.82, 0.00, 0.13],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-3.34, -4.09, 0.07],
            },
            HullPoint {
                part: WingRight,
                at_m: [-3.34, 4.09, 0.07],
            },
            HullPoint {
                part: Engine,
                at_m: [-5.32, 0.00, 0.30],
            },
            HullPoint {
                part: WingRight,
                at_m: [-1.49, 3.73, 0.22],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-1.49, -3.73, 0.22],
            },
            HullPoint {
                part: WingRight,
                at_m: [-2.49, 4.02, -0.01],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-2.79, -4.08, 0.00],
            },
            HullPoint {
                part: Engine,
                at_m: [-5.38, 0.24, -0.14],
            },
            HullPoint {
                part: Fin,
                at_m: [-5.31, 0.00, -2.60],
            },
            HullPoint {
                part: Cockpit,
                at_m: [4.21, 0.30, -0.91],
            },
            HullPoint {
                part: Cockpit,
                at_m: [4.26, -0.23, -0.97],
            },
            HullPoint {
                part: Fin,
                at_m: [-4.72, 0.00, -2.75],
            },
        ],
    },
    Hull {
        id: "xf15",
        tail_from_m: -4.85,
        boxes: &[
            HullBox {
                part: Engine,
                centre_m: [-6.92, 0.00, -0.04],
                half_m: [1.39, 1.89, 0.54],
            },
            HullBox {
                part: Engine,
                centre_m: [-4.14, 0.00, 0.05],
                half_m: [1.39, 1.90, 0.71],
            },
            HullBox {
                part: Fuselage,
                centre_m: [-1.36, 0.00, 0.13],
                half_m: [1.39, 1.72, 0.68],
            },
            HullBox {
                part: Fuselage,
                centre_m: [1.42, 0.00, 0.02],
                half_m: [1.39, 1.90, 0.79],
            },
            HullBox {
                part: Cockpit,
                centre_m: [4.20, 0.00, -0.16],
                half_m: [1.39, 1.90, 0.97],
            },
            HullBox {
                part: Cockpit,
                centre_m: [6.98, 0.00, -0.16],
                half_m: [1.39, 0.72, 0.97],
            },
            HullBox {
                part: Cockpit,
                centre_m: [9.76, 0.00, 0.34],
                half_m: [1.39, 0.52, 0.42],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-1.97, -2.36, -0.23],
                half_m: [5.99, 0.46, 0.39],
            },
            HullBox {
                part: WingRight,
                centre_m: [-1.97, 2.36, -0.23],
                half_m: [5.99, 0.46, 0.39],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.56, -3.29, -0.40],
                half_m: [5.56, 0.46, 0.54],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.56, 3.29, -0.40],
                half_m: [5.56, 0.46, 0.54],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-4.46, -4.22, -0.09],
                half_m: [3.84, 0.46, 0.21],
            },
            HullBox {
                part: WingRight,
                centre_m: [-4.46, 4.22, -0.09],
                half_m: [3.84, 0.46, 0.21],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-2.96, -5.15, -0.20],
                half_m: [1.40, 0.46, 0.05],
            },
            HullBox {
                part: WingRight,
                centre_m: [-2.96, 5.15, -0.20],
                half_m: [1.40, 0.46, 0.05],
            },
            HullBox {
                part: WingLeft,
                centre_m: [-3.30, -6.08, -0.18],
                half_m: [0.79, 0.46, 0.05],
            },
            HullBox {
                part: WingRight,
                centre_m: [-3.30, 6.08, -0.19],
                half_m: [0.79, 0.46, 0.05],
            },
            HullBox {
                part: Fin,
                centre_m: [-5.84, -1.70, -1.54],
                half_m: [1.06, 0.05, 0.59],
            },
            HullBox {
                part: Fin,
                centre_m: [-5.84, 1.70, -1.54],
                half_m: [1.06, 0.05, 0.59],
            },
            HullBox {
                part: Fin,
                centre_m: [-6.25, -1.70, -2.73],
                half_m: [0.71, 0.05, 0.59],
            },
            HullBox {
                part: Fin,
                centre_m: [-6.25, 1.70, -2.73],
                half_m: [0.71, 0.05, 0.59],
            },
        ],
        points: &[
            HullPoint {
                part: Cockpit,
                at_m: [9.32, -0.16, 0.79],
            },
            HullPoint {
                part: WingRight,
                at_m: [-8.31, 4.33, 0.10],
            },
            HullPoint {
                part: Cockpit,
                at_m: [11.15, 0.00, 0.53],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-8.31, -4.33, 0.10],
            },
            HullPoint {
                part: WingRight,
                at_m: [-3.35, 6.54, -0.18],
            },
            HullPoint {
                part: WingLeft,
                at_m: [-3.00, -6.54, -0.17],
            },
            HullPoint {
                part: Cockpit,
                at_m: [10.81, -0.29, 0.52],
            },
            HullPoint {
                part: Cockpit,
                at_m: [10.79, 0.30, 0.51],
            },
            HullPoint {
                part: Fin,
                at_m: [-7.06, -1.71, -3.30],
            },
            HullPoint {
                part: WingLeft,
                at_m: [2.49, -3.72, -1.07],
            },
            HullPoint {
                part: Fin,
                at_m: [-7.06, 1.71, -3.30],
            },
            HullPoint {
                part: WingRight,
                at_m: [2.39, 3.75, -1.08],
            },
            HullPoint {
                part: Cockpit,
                at_m: [6.94, 0.13, -1.12],
            },
            HullPoint {
                part: Cockpit,
                at_m: [10.17, -0.08, 0.06],
            },
            HullPoint {
                part: Fin,
                at_m: [-5.69, 1.71, -3.31],
            },
            HullPoint {
                part: Fin,
                at_m: [-5.69, -1.71, -3.31],
            },
        ],
    },
];
