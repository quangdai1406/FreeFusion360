//! Stock, facing, outline contour and safety gate limits shared by `calibr cam`, AXP and the app.

use crate::pocket_clearance::sticks_out;
use crate::post::PostDialect;
use crate::safety::SafetyGateConfig;
use crate::toolpath::{AdaptivePocketConfig, Contour2dConfig, ContourSide, TriangleSurface};
use crate::tools::StockSpec;

const TOP_ALLOWANCE_MM: f64 = 1.0;

/// Facing and zero allowance contour setup for one part, and the gate limits that judge it.
#[derive(Debug, Clone)]
pub struct OutlineMilling {
    /// Box stock around the part.
    pub stock: StockSpec,
    /// Upper corner of the stock.
    pub stock_max_mm: [f64; 3],
    /// Retract height.
    pub safe_z_mm: f64,
    /// Flute length of the built-in endmill.
    pub flute_length_mm: f64,
    /// Operation that faces the stock down to the part top.
    pub facing: AdaptivePocketConfig,
    /// Operation that follows the outline to the part bottom.
    pub contour: Contour2dConfig,
    /// Gate limits for the program.
    pub gates: SafetyGateConfig,
}

impl OutlineMilling {
    /// `true` when the part passes the contour outline by more than the gouge limit.
    pub fn contour_would_cut(&self, surface: &TriangleSurface) -> bool {
        sticks_out(surface, &self.contour.profile_xy, self.gates.gouge_tol_mm)
    }
}

/// Builds the setup for a part with bounds `bmin` to `bmax` and outline `profile_xy`.
pub fn outline_milling(
    bmin: [f64; 3],
    bmax: [f64; 3],
    tool_dia: f64,
    profile_xy: Vec<[f64; 2]>,
    contour_stepdown_mm: f64,
    dialect: PostDialect,
) -> OutlineMilling {
    let part_height = bmax[2] - bmin[2];
    let xy_margin = (1.5 * tool_dia).max(4.0);
    let stock_min = [bmin[0] - xy_margin, bmin[1] - xy_margin, bmin[2]];
    let stock_max = [
        bmax[0] + xy_margin,
        bmax[1] + xy_margin,
        bmax[2] + TOP_ALLOWANCE_MM,
    ];
    let safe_z = stock_max[2] + 10.0;
    let stock_span = (stock_max[0] - stock_min[0]).max(stock_max[1] - stock_min[1]);
    OutlineMilling {
        stock: StockSpec::BoxStock {
            min_mm: stock_min,
            max_mm: stock_max,
        },
        stock_max_mm: stock_max,
        safe_z_mm: safe_z,
        flute_length_mm: (part_height + TOP_ALLOWANCE_MM + 6.0).max(2.0 * tool_dia),
        facing: AdaptivePocketConfig {
            name: "Top Face Adaptive Pocket".to_string(),
            boundary_xy: vec![
                [stock_min[0], stock_min[1]],
                [stock_max[0], stock_min[1]],
                [stock_max[0], stock_max[1]],
                [stock_min[0], stock_max[1]],
            ],
            top_z_mm: stock_max[2],
            bottom_z_mm: bmax[2],
            safe_z_mm: safe_z,
            stepover_mm: (0.45 * tool_dia).max(0.25),
            stepdown_mm: TOP_ALLOWANCE_MM,
            stock_to_leave_mm: 0.0,
            trochoidal_pitch_mm: None,
        },
        contour: Contour2dConfig {
            name: "Outer Profile 2.5D Contour".to_string(),
            profile_xy,
            side: ContourSide::Outer,
            top_z_mm: bmax[2],
            bottom_z_mm: bmin[2],
            safe_z_mm: safe_z,
            stepdown_mm: contour_stepdown_mm,
            lead_radius_mm: (0.5 * tool_dia).max(1.0),
            stock_to_leave_mm: 0.0,
        },
        gates: SafetyGateConfig {
            dialect,
            min_rapid_z_mm: stock_max[2],
            gouge_tol_mm: 0.05,
            collision_tol_mm: 0.0,
            dexel_resolution_mm: (stock_span / 48.0).clamp(0.5, 2.5),
            expect_indexed_planes: false,
        },
    }
}
