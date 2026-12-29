//! A solid as its checks see it: vertices, edges on their curves, faces on their surfaces with their loops, and the
//! shells and bodies they make ([`Model`]), whatever it was made from: a file that was read, or a solid in memory. All
//! by index; whoever fills it keeps what else it knows of each (a file's record numbers) beside it.
//!
//! [`of_brep`](of_brep::of_brep) makes it from a solid in memory, as that solid's file would read back. [`check`] finds
//! its bodies' defects ([`checks`]), [`gaps`] how far its parts lie from each other, and [`judge`](judge::judge) says of
//! a solid in memory whether it is valid, and which of its faces are to blame. [`curves`] and [`params`] follow its
//! edges and its surfaces.
//!
//! The model is not trusted: an index past its lists, a curve or surface that cannot be evaluated or a list of the
//! wrong length gives a defect, a loop not judged or no answer, never a panic.

use super::brep::Frame;
use super::geom::{V3, scale, sub};
use super::surface::Surface as Analytic;
use super::watch::vec_bytes;

mod chart;
pub mod checks;
pub mod curves;
pub mod gaps;
pub mod judge;
pub mod of_brep;
pub mod params;
pub mod surfaces;
mod tree;

pub use checks::{Checks, Defect, DefectKind, Note, Part, Said, check, mesh_crosses};

/// Bodies' boundaries, in millimetres and radians.
#[derive(Clone, Debug, Default)]
pub struct Model {
    pub vertices: Vec<V3>,
    pub edges: Vec<Edge>,
    /// Every face, those no body reaches too (`body` None).
    pub faces: Vec<Face>,
    pub bodies: Vec<Body>,
    /// The distance the model states it is accurate to, in millimetres, where it states one.
    pub uncertainty: Option<f64>,
}

/// A body: a solid (its outer shell first, then its voids) or an open sheet (its shells, open or closed).
#[derive(Clone, Debug)]
pub struct Body {
    pub sheet: bool,
    pub shells: Vec<Shell>,
}

/// A shell: its faces, each as given or turned round (true); whether it bounds a void of its body; whether it is said
/// to be closed.
#[derive(Clone, Debug)]
pub struct Shell {
    pub faces: Vec<(usize, bool)>,
    pub void: bool,
    pub closed: bool,
}

/// A face: its surface, whether its normal is the surface's (`same_sense`), its bounds; its body, if one reaches it.
#[derive(Clone, Debug)]
pub struct Face {
    pub surface: Surface,
    pub same_sense: bool,
    pub bounds: Vec<Bound>,
    pub body: Option<usize>,
}

/// A face's bound: its loop, run as given (`orientation`) or reversed; whether it is said to be the outer one.
#[derive(Clone, Debug)]
pub struct Bound {
    pub outer: bool,
    pub orientation: bool,
    pub lp: Loop,
}

#[derive(Clone, Debug)]
pub enum Loop {
    /// (edge, run from its start to its end) in turn.
    Edges(Vec<(usize, bool)>),
    /// One vertex (a sphere's pole, a cone's apex).
    Vertex(usize),
    /// A loop of a type not read, or one that could not be, by its type.
    Unread(String),
}

/// An edge from its start vertex to its end along its curve, run the curve's way (`same_sense`) or against it.
#[derive(Clone, Debug)]
pub struct Edge {
    pub start: usize,
    pub end: usize,
    pub curve: Curve,
    pub same_sense: bool,
}

#[derive(Clone, Debug)]
pub enum Curve {
    /// Through `origin` along the unit `dir`.
    Line {
        origin: V3,
        dir: V3,
    },
    /// Round `frame.axis` from `frame.ref_dir`.
    Circle {
        frame: Frame,
        radius: f64,
    },
    /// Round `frame.axis`, its first semi-axis along `frame.ref_dir`.
    Ellipse {
        frame: Frame,
        semi_axis_1: f64,
        semi_axis_2: f64,
    },
    BSpline(BSplineCurve),
    /// Straight between its points in turn.
    Polyline(Vec<V3>),
    /// A curve of a type not read (or one that could not be), by its type.
    Unread(String),
}

/// A B-spline curve: its degree, control points, weights where it is rational, and every knot (repeated as it
/// counts).
#[derive(Clone, Debug)]
pub struct BSplineCurve {
    pub degree: usize,
    pub control: Vec<V3>,
    pub weights: Option<Vec<f64>>,
    pub knots: Vec<f64>,
}

#[derive(Clone, Debug)]
pub enum Surface {
    /// Its normal along `frame.axis`.
    Plane {
        frame: Frame,
    },
    Cylinder {
        frame: Frame,
        radius: f64,
    },
    /// Its radius where `frame.origin` is, widening along `frame.axis` at `half_angle`.
    Cone {
        frame: Frame,
        radius: f64,
        half_angle: f64,
    },
    Sphere {
        frame: Frame,
        radius: f64,
    },
    Torus {
        frame: Frame,
        major: f64,
        minor: f64,
    },
    BSpline(BSplineSurface),
    /// The profile turned round the axis through `origin` along the unit `axis`.
    Revolution {
        profile: Box<Curve>,
        origin: V3,
        axis: V3,
    },
    /// The profile swept along `along` (its length the sweep's).
    Extrusion {
        profile: Box<Curve>,
        along: V3,
    },
    /// A surface of a type not read (or one that could not be), by its type ("" where the face names none).
    Unread(String),
}

/// A B-spline surface: degrees in u and v, control points `control[i][j]` (i along u), weights where it is rational,
/// and every knot of each direction.
#[derive(Clone, Debug)]
pub struct BSplineSurface {
    pub u_degree: usize,
    pub v_degree: usize,
    pub control: Vec<Vec<V3>>,
    pub weights: Option<Vec<Vec<f64>>>,
    pub u_knots: Vec<f64>,
    pub v_knots: Vec<f64>,
}

impl Surface {
    /// What it holds beside itself, in bytes.
    pub fn bytes(&self) -> usize {
        match self {
            Surface::BSpline(s) => {
                let rows: usize = s.control.iter().map(vec_bytes).sum();
                let weights = s.weights.as_ref().map_or(0, |w| vec_bytes(w) + w.iter().map(vec_bytes).sum::<usize>());
                vec_bytes(&s.control) + rows + weights + vec_bytes(&s.u_knots) + vec_bytes(&s.v_knots)
            }
            Surface::Revolution { profile, .. } | Surface::Extrusion { profile, .. } => size_of::<Curve>() + profile.bytes(),
            _ => 0,
        }
    }

    /// The surface type readably: "plane", "cylinder", "cone", "sphere", "torus", "B-spline
    /// surface", "rational B-spline surface", "surface of revolution", "surface of linear extrusion", or the type of
    /// one not read in lower case ("offset surface"; "unknown surface" where there is none).
    pub fn type_name(&self) -> String {
        match self {
            Surface::Plane { .. } => "plane".into(),
            Surface::Cylinder { .. } => "cylinder".into(),
            Surface::Cone { .. } => "cone".into(),
            Surface::Sphere { .. } => "sphere".into(),
            Surface::Torus { .. } => "torus".into(),
            Surface::BSpline(s) => if s.weights.is_some() { "rational B-spline surface" } else { "B-spline surface" }.into(),
            Surface::Revolution { .. } => "surface of revolution".into(),
            Surface::Extrusion { .. } => "surface of linear extrusion".into(),
            Surface::Unread(name) => type_name(name),
        }
    }

    /// The analytic surface it is (plane, cylinder, cone, sphere, torus), None for any other (a cone of no positive
    /// half angle too).
    pub fn analytic(&self) -> Option<Analytic> {
        Some(match *self {
            Surface::Plane { frame } => Analytic::Plane { origin: frame.origin, normal: frame.axis },
            Surface::Cylinder { frame, radius } => Analytic::Cylinder { axis: frame.axis, point: frame.origin, radius },
            Surface::Cone { frame, radius, half_angle } => {
                if !(half_angle > 0.0) {
                    return None;
                }
                Analytic::Cone { axis: frame.axis, apex: sub(frame.origin, scale(frame.axis, radius / half_angle.tan())), half_angle }
            }
            Surface::Sphere { frame, radius } => Analytic::Sphere { center: frame.origin, radius },
            Surface::Torus { frame, major, minor } => Analytic::Torus { axis: frame.axis, center: frame.origin, major, minor },
            _ => return None,
        })
    }
}

/// The type of a surface not read, readably, from the name its source gives it (a STEP file's, in capitals): a B-spline surface's (simple or complex) by its kind, any other in lower case with
/// spaces ("" is an "unknown surface").
fn type_name(name: &str) -> String {
    if name.contains("B_SPLINE_SURFACE") {
        return if name.contains("RATIONAL_B_SPLINE_SURFACE") { "rational B-spline surface" } else { "B-spline surface" }.into();
    }
    match name {
        "PLANE" => "plane".into(),
        "CYLINDRICAL_SURFACE" => "cylinder".into(),
        "CONICAL_SURFACE" => "cone".into(),
        "SPHERICAL_SURFACE" => "sphere".into(),
        "TOROIDAL_SURFACE" => "torus".into(),
        "" => "unknown surface".into(),
        n => n.to_lowercase().replace('_', " "),
    }
}

impl Curve {
    /// What it holds beside itself, in bytes.
    pub fn bytes(&self) -> usize {
        match self {
            Curve::BSpline(c) => vec_bytes(&c.control) + c.weights.as_ref().map_or(0, vec_bytes) + vec_bytes(&c.knots),
            Curve::Polyline(ps) => vec_bytes(ps),
            _ => 0,
        }
    }

    /// The curve's type readably ("line", "circle", "ellipse", "B-spline curve", "polyline", or the type of one not
    /// read in lower case).
    pub fn type_name(&self) -> String {
        match self {
            Curve::Line { .. } => "line".into(),
            Curve::Circle { .. } => "circle".into(),
            Curve::Ellipse { .. } => "ellipse".into(),
            Curve::BSpline(c) => if c.weights.is_some() { "rational B-spline curve" } else { "B-spline curve" }.into(),
            Curve::Polyline(_) => "polyline".into(),
            Curve::Unread(n) => n.to_lowercase().replace('_', " "),
        }
    }
}

#[cfg(test)]
mod tests;
