//! The solid (untessellator-core's `brep::Brep`) as STEP AP214: one MANIFOLD_SOLID_BREP per body, every face an
//! ADVANCED_FACE on its surface, every edge an EDGE_CURVE on its line, circle or B-spline.

use super::report::joined;
use std::fmt::{self, Display, Write};
use untessellator_core::brep::{Brep, EdgeCurve, FaceSurface, Frame};
use untessellator_core::geom::V3;

/// The STEP file of the solid, its product named `name`.
pub fn write(brep: &Brep, name: &str) -> String {
    let mut w = Step::default();
    let ctx = w.header(name, brep.tolerance);
    // each vertex's entity, written when an edge first reaches it
    let mut vertex_ent: Vec<Option<usize>> = vec![None; brep.vertices.len()];
    let mut edge_ent = Vec::with_capacity(brep.edges.len());
    for e in &brep.edges {
        let mut vx = |w: &mut Step, v: usize| {
            *vertex_ent[v].get_or_insert_with(|| {
                let c = w.point(brep.vertices[v]);
                w.add(format_args!("VERTEX_POINT('',#{c})"))
            })
        };
        let (a, b) = (vx(&mut w, e.start), vx(&mut w, e.end));
        let curve = w.curve(&e.curve);
        edge_ent.push(w.add(format_args!("EDGE_CURVE('',#{a},#{b},#{curve},.T.)")));
    }
    let mut shells: Vec<Vec<usize>> = vec![Vec::new(); brep.bodies];
    for f in &brep.faces {
        let surf = w.surface(&f.surface);
        let mut bounds = Vec::with_capacity(f.loops.len());
        for lp in &f.loops {
            let oes = joined(lp.iter().map(|&(e, fw)| Ref(w.add(format_args!("ORIENTED_EDGE('',*,*,#{},{})", edge_ent[e], b(fw))))), ",");
            let lp = w.add(format_args!("EDGE_LOOP('',({oes}))"));
            bounds.push(Ref(w.add(format_args!("FACE_BOUND('',#{lp},.T.)"))));
        }
        let af = w.add(format_args!("ADVANCED_FACE('',({}),#{surf},{})", joined(&bounds, ","), b(f.same_sense)));
        shells[f.body].push(af);
    }
    let solids: Vec<Ref> = shells
        .iter()
        .map(|s| {
            let sh = w.add(format_args!("CLOSED_SHELL('',({}))", joined(s.iter().map(|&f| Ref(f)), ",")));
            Ref(w.add(format_args!("MANIFOLD_SOLID_BREP('',#{sh})")))
        })
        .collect();
    w.footer(ctx, &solids);
    w.text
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
                    if uniq.last() == Some(&k) {
                        *mult.last_mut().unwrap() += 1;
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
