//! The solid (untessellator-core's `brep::Brep`) as STEP AP214: one MANIFOLD_SOLID_BREP per body (a BREP_WITH_VOIDS
//! for one with cavities), every face an ADVANCED_FACE on its surface, every edge an EDGE_CURVE on its line, circle
//! or B-spline.
//!
//! A face that winds round its closed surface (a band round a cylinder, cone, sphere or torus, a cap round a sphere's
//! pole or a cone's apex) is written with a seam, as STEP's writers give one and its readers expect: one edge along
//! the surface's closing direction used twice in the face's one loop, once each way (`seams`). The seams are the
//! file's, not the solid's: the `Brep` is written as it is otherwise, its edges split only where a seam ends on one.

mod measure;
mod read;
mod seams;

pub use measure::{BodyMeasure, Measure, edge_points, measure};

pub use read::{BSplineCurve, BSplineSurface, Body, Bound, Curve, Edge, Face, Loop, Model, Shell, Surface, read};

use super::report::joined;
use std::fmt::{self, Display, Write};
use untessellator_core::brep::{Brep, EdgeCurve, FaceSurface, Frame};
use untessellator_core::geom::{V3, add, cross, scale};

/// The seams a STEP file was given: seam edges added to faces that wind round their surface, and the faces winding
/// round theirs that no seam was found for (written with their loops alone, as legal STEP; a reader adds their
/// seams itself).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seams {
    pub added: usize,
    pub left: usize,
}

/// The STEP file of the solid, its product named `name`.
pub fn write(brep: &Brep, name: &str) -> String {
    write_with_seams(brep, name).0
}

/// The STEP file of the solid, its product named `name`, and the seams it was given.
pub fn write_with_seams(brep: &Brep, name: &str) -> (String, Seams) {
    written(brep, name, true)
}

/// The STEP file of the solid as the model holds it, with no seams: every face bounded by its loops alone, a face
/// that winds round its surface too (legal STEP, which a reader gives its seams itself). Each of the model's
/// vertices, edges and faces is a record of the file, in its order: for checking the writer against the model.
pub fn write_without_seams(brep: &Brep, name: &str) -> String {
    written(brep, name, false).0
}

fn written(brep: &Brep, name: &str, seamed: bool) -> (String, Seams) {
    let sealed = seams::seal(brep, seamed);
    let mut w = Step::default();
    let ctx = w.header(name, brep.tolerance);
    // each vertex's entity, written when an edge first reaches it, and each curve's, when an edge first runs on it;
    // an edge naming a vertex or curve the solid has not is not written (None), a loop naming such an edge is left
    // out of its face, and a face left with none of the loops it had out of its shell: never a reference to nothing
    let mut vertex_ent: Vec<Option<usize>> = vec![None; sealed.vertices.len()];
    let mut curve_ent: Vec<Option<usize>> = vec![None; sealed.curves.len()];
    let mut edge_ent: Vec<Option<usize>> = Vec::with_capacity(sealed.edges.len());
    for e in &sealed.edges {
        let (Some(pa), Some(pb), Some(src)) = (sealed.vertices.get(e.start), sealed.vertices.get(e.end), sealed.curves.get(e.curve)) else {
            edge_ent.push(None);
            continue;
        };
        let mut vx = |w: &mut Step, v: usize, p: V3| {
            vertex_ent.get_mut(v).map(|slot| {
                *slot.get_or_insert_with(|| {
                    let c = w.point(p);
                    w.add(format_args!("VERTEX_POINT('',#{c})"))
                })
            })
        };
        let (Some(a), Some(b)) = (vx(&mut w, e.start, *pa), vx(&mut w, e.end, *pb)) else {
            edge_ent.push(None);
            continue;
        };
        let curve = match curve_ent.get(e.curve).copied().flatten() {
            Some(c) => c,
            None => {
                let c = w.curve(src.curve());
                if let Some(slot) = curve_ent.get_mut(e.curve) {
                    *slot = Some(c);
                }
                c
            }
        };
        edge_ent.push(Some(w.add(format_args!("EDGE_CURVE('',#{a},#{b},#{curve},.T.)"))));
    }
    let mut shells: Vec<Vec<usize>> = vec![Vec::new(); brep.shells.len()];
    for (fi, (f, loops)) in brep.faces.iter().zip(&sealed.loops).enumerate() {
        // a void's closed shell is written facing out of its cavity, as STEP's closed shells face, and turned round
        // by the ORIENTED_CLOSED_SHELL that makes it a void: each face's sense and loops reversed
        let void = brep.shells.get(f.shell).is_some_and(|sh| sh.void);
        let written: Vec<Vec<(usize, bool)>> = loops
            .iter()
            .filter_map(|lp| lp.iter().map(|&(e, fw)| edge_ent.get(e).copied().flatten().map(|x| (x, fw))).collect::<Option<Vec<_>>>())
            .filter(|lp| !lp.is_empty())
            .collect();
        if written.is_empty() && !loops.is_empty() {
            continue;
        }
        // a sphere turned to the axis its face's loops go round (its seam's)
        let turned = match (&f.surface, sealed.frames.get(fi).copied().flatten()) {
            (FaceSurface::Sphere { radius, .. }, Some(frame)) => Some(FaceSurface::Sphere { frame, radius: *radius }),
            _ => None,
        };
        let surf = w.surface(turned.as_ref().unwrap_or(&f.surface));
        let mut bounds = Vec::with_capacity(written.len());
        for lp in &written {
            let oes = joined(lp.iter().map(|&(x, fw)| Ref(w.add(format_args!("ORIENTED_EDGE('',*,*,#{x},{})", b(fw))))), ",");
            let lp = w.add(format_args!("EDGE_LOOP('',({oes}))"));
            bounds.push(Ref(w.add(format_args!("FACE_BOUND('',#{lp},{})", b(!void)))));
        }
        if loops.is_empty() {
            bounds.extend(w.whole(&f.surface, f.same_sense != void).map(Ref));
        }
        let af = w.add(format_args!("ADVANCED_FACE('',({}),#{surf},{})", joined(&bounds, ","), b(f.same_sense != void)));
        if let Some(sh) = shells.get_mut(f.shell) {
            sh.push(af);
        }
    }
    // each body: its outer shell, its voids, and the solid
    let mut solids = Vec::with_capacity(brep.bodies);
    for body in 0..brep.bodies {
        let of = |void: bool| (0..brep.shells.len()).filter(move |&s| brep.shells[s].body == body && brep.shells[s].void == void);
        let Some(outer) = of(false).next() else { continue };
        let closed = |w: &mut Step, s: usize| w.add(format_args!("CLOSED_SHELL('',({}))", joined(shells[s].iter().map(|&f| Ref(f)), ",")));
        let outer = closed(&mut w, outer);
        let voids: Vec<Ref> = of(true)
            .map(|s| {
                let c = closed(&mut w, s);
                Ref(w.add(format_args!("ORIENTED_CLOSED_SHELL('',*,#{c},.F.)")))
            })
            .collect();
        solids.push(Ref(if voids.is_empty() {
            w.add(format_args!("MANIFOLD_SOLID_BREP('',#{outer})"))
        } else {
            w.add(format_args!("BREP_WITH_VOIDS('',#{outer},({}))", joined(&voids, ",")))
        }));
    }
    w.footer(ctx, &solids);
    (w.text, Seams { added: sealed.seams, left: sealed.left })
}

/// A reference to an entity: `#` and its number.
struct Ref(usize);

impl Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

fn b(v: bool) -> &'static str {
    if v { ".T." } else { ".F." }
}

/// A STEP real: always with a decimal point.
fn r(x: f64) -> String {
    if x == 0.0 { "0.".into() } else { format!("{x:.15E}") }
}

#[derive(Default)]
struct Step {
    text: String,
    n: usize,
    /// The product's shape, which the representation is linked to.
    pds: usize,
}

impl Step {
    /// The entity `e`, numbered next: its number.
    fn add(&mut self, e: fmt::Arguments) -> usize {
        self.n += 1;
        let _ = write!(self.text, "#{}=", self.n);
        let _ = self.text.write_fmt(e);
        self.text.push_str(";\n");
        self.n
    }
    fn point(&mut self, p: V3) -> usize {
        self.add(format_args!("CARTESIAN_POINT('',({},{},{}))", r(p[0]), r(p[1]), r(p[2])))
    }
    fn dir(&mut self, d: V3) -> usize {
        self.add(format_args!("DIRECTION('',({},{},{}))", r(d[0]), r(d[1]), r(d[2])))
    }
    fn placement(&mut self, f: &Frame) -> usize {
        let (p, a, x) = (self.point(f.origin), self.dir(f.axis), self.dir(f.ref_dir));
        self.add(format_args!("AXIS2_PLACEMENT_3D('',#{p},#{a},#{x})"))
    }

    /// The header and the product and context entities; returns the representation context.
    fn header(&mut self, name: &str, tol: f64) -> usize {
        let name: String = name.chars().filter(|c| c.is_ascii_graphic() && *c != '\'' && *c != '\\').collect();
        let _ = write!(
            self.text,
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('untessellator B-rep'),'2;1');\n\
             FILE_NAME('{name}.step','',(''),(''),'untessellator','untessellator','');\n\
             FILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n"
        );
        let app = self.add(format_args!("APPLICATION_CONTEXT('automotive design')"));
        self.add(format_args!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{app})"));
        let pc = self.add(format_args!("PRODUCT_CONTEXT('',#{app},'mechanical')"));
        let pdc = self.add(format_args!("PRODUCT_DEFINITION_CONTEXT('part definition',#{app},'design')"));
        let prod = self.add(format_args!("PRODUCT('{name}','{name}','',(#{pc}))"));
        let pdf = self.add(format_args!("PRODUCT_DEFINITION_FORMATION('','',#{prod})"));
        let pd = self.add(format_args!("PRODUCT_DEFINITION('design','',#{pdf},#{pdc})"));
        let pds = self.add(format_args!("PRODUCT_DEFINITION_SHAPE('','',#{pd})"));
        let len = self.add(format_args!("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))"));
        let ang = self.add(format_args!("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))"));
        let sol = self.add(format_args!("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())"));
        let unc =
            self.add(format_args!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({}),#{len},'distance_accuracy_value','confusion accuracy')", r(tol)));
        let ctx = self.add(format_args!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{unc}))\
             GLOBAL_UNIT_ASSIGNED_CONTEXT((#{len},#{ang},#{sol}))REPRESENTATION_CONTEXT('3D','3D'))"
        ));
        // the product's shape is linked in footer, once the solids are known
        self.pds = pds;
        ctx
    }

    fn footer(&mut self, ctx: usize, solids: &[Ref]) {
        let origin = self.placement(&Frame::new([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
        let rep = self.add(format_args!("ADVANCED_BREP_SHAPE_REPRESENTATION('',({},#{origin}),#{ctx})", joined(solids, ",")));
        let pds = self.pds;
        self.add(format_args!("SHAPE_DEFINITION_REPRESENTATION(#{pds},#{rep})"));
        self.text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    }

    /// The bound of a face that is the whole of its closed surface (STEP gives every face one), its normal along
    /// the surface's (`along`) or against it: a sphere's, a vertex loop at its pole; a torus's, its seams, the outer
    /// parallel and the meridian through the reference direction, each run both ways round the square of its
    /// parameters. None for a surface that is not closed.
    fn whole(&mut self, s: &FaceSurface, along: bool) -> Option<usize> {
        match s {
            FaceSurface::Sphere { frame, radius } => {
                let c = self.point(add(frame.origin, scale(frame.axis, *radius)));
                let v = self.add(format_args!("VERTEX_POINT('',#{c})"));
                let lp = self.add(format_args!("VERTEX_LOOP('',#{v})"));
                Some(self.add(format_args!("FACE_BOUND('',#{lp},.T.)")))
            }
            FaceSurface::Torus { frame, major, minor } => {
                let c = self.point(add(frame.origin, scale(frame.ref_dir, major + minor)));
                let v = self.add(format_args!("VERTEX_POINT('',#{c})"));
                // the parallel round the axis, and the meridian round the tube: both start at the vertex and run
                // the way their parameter grows (the meridian's axis, the reference direction cross the axis)
                let parallel = self.curve(&EdgeCurve::Circle { frame: *frame, radius: major + minor });
                let tube =
                    Frame { origin: add(frame.origin, scale(frame.ref_dir, *major)), axis: cross(frame.ref_dir, frame.axis), ref_dir: frame.ref_dir };
                let meridian = self.curve(&EdgeCurve::Circle { frame: tube, radius: *minor });
                let p = self.add(format_args!("EDGE_CURVE('',#{v},#{v},#{parallel},.T.)"));
                let m = self.add(format_args!("EDGE_CURVE('',#{v},#{v},#{meridian},.T.)"));
                let oes: Vec<Ref> = [(p, true), (m, true), (p, false), (m, false)]
                    .map(|(e, fw)| Ref(self.add(format_args!("ORIENTED_EDGE('',*,*,#{e},{})", b(fw)))))
                    .into();
                let lp = self.add(format_args!("EDGE_LOOP('',({}))", joined(&oes, ",")));
                Some(self.add(format_args!("FACE_BOUND('',#{lp},{})", b(along))))
            }
            _ => None,
        }
    }

    fn surface(&mut self, s: &FaceSurface) -> usize {
        match s {
            FaceSurface::Plane { frame } => {
                let pl = self.placement(frame);
                self.add(format_args!("PLANE('',#{pl})"))
            }
            FaceSurface::Cylinder { frame, radius } => {
                let pl = self.placement(frame);
                self.add(format_args!("CYLINDRICAL_SURFACE('',#{pl},{})", r(*radius)))
            }
            FaceSurface::Cone { frame, radius, half_angle } => {
                let pl = self.placement(frame);
                self.add(format_args!("CONICAL_SURFACE('',#{pl},{},{})", r(*radius), r(*half_angle)))
            }
            FaceSurface::Sphere { frame, radius } => {
                let pl = self.placement(frame);
                self.add(format_args!("SPHERICAL_SURFACE('',#{pl},{})", r(*radius)))
            }
            FaceSurface::Torus { frame, major, minor } => {
                let pl = self.placement(frame);
                self.add(format_args!("TOROIDAL_SURFACE('',#{pl},{},{})", r(*major), r(*minor)))
            }
        }
    }

    fn curve(&mut self, c: &EdgeCurve) -> usize {
        match c {
            EdgeCurve::Line { origin, dir, length } => {
                let (pa, d) = (self.point(*origin), self.dir(*dir));
                let v = self.add(format_args!("VECTOR('',#{d},{})", r(*length)));
                self.add(format_args!("LINE('',#{pa},#{v})"))
            }
            EdgeCurve::Circle { frame, radius } => {
                let pl = self.placement(frame);
                self.add(format_args!("CIRCLE('',#{pl},{})", r(*radius)))
            }
            EdgeCurve::BSpline { degree, control, knots } => {
                let pts = joined(control.iter().map(|&c| Ref(self.point(c))), ",");
                let (mut mult, mut uniq): (Vec<usize>, Vec<f64>) = (vec![], vec![]);
                for &k in knots {
                    if let (Some(&u), Some(m)) = (uniq.last(), mult.last_mut())
                        && u == k
                    {
                        *m += 1;
                    } else {
                        uniq.push(k);
                        mult.push(1);
                    }
                }
                self.add(format_args!(
                    "B_SPLINE_CURVE_WITH_KNOTS('',{degree},({pts}),.UNSPECIFIED.,.F.,.F.,({}),({}),.UNSPECIFIED.)",
                    joined(&mult, ","),
                    joined(uniq.iter().map(|&k| r(k)), ",")
                ))
            }
        }
    }
}
