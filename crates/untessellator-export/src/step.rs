//! The solid (untessellator-core's `brep::Brep`) as STEP AP214: one MANIFOLD_SOLID_BREP per body, every face an
//! ADVANCED_FACE on its surface, every edge an EDGE_CURVE on its line, circle or B-spline.

use std::collections::HashMap;
use std::fmt::Write;
use untessellator_core::brep::{Brep, EdgeCurve, FaceSurface, Frame};
use untessellator_core::geom::V3;

/// The STEP file of the solid, its product named `name`.
pub fn write(brep: &Brep, name: &str) -> String {
    let mut w = Step::default();
    let ctx = w.header(name, brep.tolerance);
    // each vertex's entity, written when an edge first reaches it
    let mut vertex_ent = HashMap::new();
    let mut edge_ent = Vec::with_capacity(brep.edges.len());
    for e in &brep.edges {
        let mut vx = |w: &mut Step, v: usize| {
            *vertex_ent.entry(v).or_insert_with(|| {
                let c = w.point(brep.vertices[v]);
                w.add(format!("VERTEX_POINT('',#{c})"))
            })
        };
        let (a, b) = (vx(&mut w, e.start), vx(&mut w, e.end));
        let curve = w.curve(&e.curve);
        edge_ent.push(w.add(format!("EDGE_CURVE('',#{a},#{b},#{curve},.T.)")));
    }
    let mut shells: Vec<Vec<usize>> = vec![Vec::new(); brep.bodies];
    for f in &brep.faces {
        let surf = w.surface(&f.surface);
        let mut bounds = Vec::new();
        for lp in &f.loops {
            let oes: Vec<String> = lp
                .iter()
                .map(|&(e, fw)| {
                    format!(
                        "#{}",
                        w.add(format!("ORIENTED_EDGE('',*,*,#{},{})", edge_ent[e], b(fw)))
                    )
                })
                .collect();
            let lp = w.add(format!("EDGE_LOOP('',({}))", oes.join(",")));
            bounds.push(format!("#{}", w.add(format!("FACE_BOUND('',#{lp},.T.)"))));
        }
        let af = w.add(format!(
            "ADVANCED_FACE('',({}),#{surf},{})",
            bounds.join(","),
            b(f.same_sense)
        ));
        shells[f.body].push(af);
    }
    let solids: Vec<String> = shells
        .iter()
        .map(|s| {
            let list: Vec<String> = s.iter().map(|f| format!("#{f}")).collect();
            let sh = w.add(format!("CLOSED_SHELL('',({}))", list.join(",")));
            format!("#{}", w.add(format!("MANIFOLD_SOLID_BREP('',#{sh})")))
        })
        .collect();
    w.footer(ctx, &solids);
    w.text
}

fn b(v: bool) -> &'static str {
    if v {
        ".T."
    } else {
        ".F."
    }
}

/// A STEP real: always with a decimal point.
fn r(x: f64) -> String {
    if x == 0.0 {
        "0.".into()
    } else {
        format!("{x:.15E}")
    }
}

#[derive(Default)]
struct Step {
    text: String,
    n: usize,
    /// The product's shape, which the representation is linked to.
    pds: usize,
}

impl Step {
    fn add(&mut self, e: String) -> usize {
        self.n += 1;
        let _ = writeln!(self.text, "#{}={};", self.n, e);
        self.n
    }
    fn point(&mut self, p: V3) -> usize {
        self.add(format!(
            "CARTESIAN_POINT('',({},{},{}))",
            r(p[0]),
            r(p[1]),
            r(p[2])
        ))
    }
    fn dir(&mut self, d: V3) -> usize {
        self.add(format!(
            "DIRECTION('',({},{},{}))",
            r(d[0]),
            r(d[1]),
            r(d[2])
        ))
    }
    fn placement(&mut self, f: &Frame) -> usize {
        let (p, a, x) = (self.point(f.origin), self.dir(f.axis), self.dir(f.ref_dir));
        self.add(format!("AXIS2_PLACEMENT_3D('',#{p},#{a},#{x})"))
    }

    /// The header and the product and context entities; returns the representation context.
    fn header(&mut self, name: &str, tol: f64) -> usize {
        let name: String = name
            .chars()
            .filter(|c| c.is_ascii_graphic() && *c != '\'' && *c != '\\')
            .collect();
        let _ = write!(
            self.text,
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('untessellator B-rep'),'2;1');\n\
             FILE_NAME('{name}.step','',(''),(''),'untessellator','untessellator','');\n\
             FILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n"
        );
        let app = self.add("APPLICATION_CONTEXT('automotive design')".into());
        self.add(format!(
            "APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{app})"
        ));
        let pc = self.add(format!("PRODUCT_CONTEXT('',#{app},'mechanical')"));
        let pdc = self.add(format!(
            "PRODUCT_DEFINITION_CONTEXT('part definition',#{app},'design')"
        ));
        let prod = self.add(format!("PRODUCT('{name}','{name}','',(#{pc}))"));
        let pdf = self.add(format!("PRODUCT_DEFINITION_FORMATION('','',#{prod})"));
        let pd = self.add(format!("PRODUCT_DEFINITION('design','',#{pdf},#{pdc})"));
        let pds = self.add(format!("PRODUCT_DEFINITION_SHAPE('','',#{pd})"));
        let len = self.add("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))".into());
        let ang = self.add("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))".into());
        let sol = self.add("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())".into());
        let unc = self.add(format!(
            "UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({}),#{len},'distance_accuracy_value','confusion accuracy')",
            r(tol)
        ));
        let ctx = self.add(format!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{unc}))\
             GLOBAL_UNIT_ASSIGNED_CONTEXT((#{len},#{ang},#{sol}))REPRESENTATION_CONTEXT('3D','3D'))"
        ));
        // the product's shape is linked in footer, once the solids are known
        self.pds = pds;
        ctx
    }

    fn footer(&mut self, ctx: usize, solids: &[String]) {
        let origin = self.placement(&Frame::new([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
        let rep = self.add(format!(
            "ADVANCED_BREP_SHAPE_REPRESENTATION('',({},#{origin}),#{ctx})",
            solids.join(",")
        ));
        let pds = self.pds;
        self.add(format!("SHAPE_DEFINITION_REPRESENTATION(#{pds},#{rep})"));
        self.text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    }

    fn surface(&mut self, s: &FaceSurface) -> usize {
        match s {
            FaceSurface::Plane { frame } => {
                let pl = self.placement(frame);
                self.add(format!("PLANE('',#{pl})"))
            }
            FaceSurface::Cylinder { frame, radius } => {
                let pl = self.placement(frame);
                self.add(format!("CYLINDRICAL_SURFACE('',#{pl},{})", r(*radius)))
            }
            FaceSurface::Cone {
                frame,
                radius,
                half_angle,
            } => {
                let pl = self.placement(frame);
                self.add(format!(
                    "CONICAL_SURFACE('',#{pl},{},{})",
                    r(*radius),
                    r(*half_angle)
                ))
            }
            FaceSurface::Sphere { frame, radius } => {
                let pl = self.placement(frame);
                self.add(format!("SPHERICAL_SURFACE('',#{pl},{})", r(*radius)))
            }
            FaceSurface::Torus {
                frame,
                major,
                minor,
            } => {
                let pl = self.placement(frame);
                self.add(format!(
                    "TOROIDAL_SURFACE('',#{pl},{},{})",
                    r(*major),
                    r(*minor)
                ))
            }
        }
    }

    fn curve(&mut self, c: &EdgeCurve) -> usize {
        match c {
            EdgeCurve::Line {
                origin,
                dir,
                length,
            } => {
                let (pa, d) = (self.point(*origin), self.dir(*dir));
                let v = self.add(format!("VECTOR('',#{d},{})", r(*length)));
                self.add(format!("LINE('',#{pa},#{v})"))
            }
            EdgeCurve::Circle { frame, radius } => {
                let pl = self.placement(frame);
                self.add(format!("CIRCLE('',#{pl},{})", r(*radius)))
            }
            EdgeCurve::BSpline {
                degree,
                control,
                knots,
            } => {
                let pts: Vec<String> = control
                    .iter()
                    .map(|&c| format!("#{}", self.point(c)))
                    .collect();
                let (mut mult, mut uniq): (Vec<usize>, Vec<f64>) = (vec![], vec![]);
                for &k in knots {
                    if uniq.last() == Some(&k) {
                        *mult.last_mut().unwrap() += 1;
                    } else {
                        uniq.push(k);
                        mult.push(1);
                    }
                }
                let mult: Vec<String> = mult.iter().map(|m| m.to_string()).collect();
                let uniq: Vec<String> = uniq.iter().map(|&k| r(k)).collect();
                self.add(format!(
                    "B_SPLINE_CURVE_WITH_KNOTS('',{degree},({}),.UNSPECIFIED.,.F.,.F.,({}),({}),.UNSPECIFIED.)",
                    pts.join(","),
                    mult.join(","),
                    uniq.join(",")
                ))
            }
        }
    }
}
