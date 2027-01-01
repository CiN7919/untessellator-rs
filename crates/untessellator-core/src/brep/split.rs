//! A solid of several bodies taken apart into a solid a body ([`Brep::into_bodies`]).

use super::super::geom::{V3, cross, dot, sub};
use super::super::hashing::HashMap;
use super::super::mesh::Mesh;
use super::super::watch::{Error, Watch, map_bytes, vec_bytes};
use super::{Brep, Demotion, Edge, Face, NONE, Shell, brep_bytes};

impl Brep {
    /// Its bodies, each a solid of its own as it is in this one: its shells, faces, edges, vertices and demotions, in
    /// their order, at this one's tolerance, with the volume its own facets enclose. `mesh` is the one it was built
    /// from: with each body, its facets of it, ascending, which the body's `facet_face` is by (of several bodies, a
    /// facet that became no face is no body's).
    ///
    /// # Errors
    /// [`Error::Cancelled`] when the watch said to stop, [`Error::OverQuota`] past its quota.
    pub fn into_bodies(self, mesh: &Mesh, watch: &Watch) -> Result<Vec<(Brep, Vec<usize>)>, Error> {
        if self.bodies == 1 {
            let facets = (0..self.facet_face.len()).collect();
            return Ok(vec![(self, facets)]);
        }
        let mut held = watch.charge("the solid's bodies apart");
        let whole = brep_bytes(&self);
        if held.set(whole) {
            watch.check()?;
        }
        let Brep { tolerance, bodies, shells, vertices, edges, faces, demotions, facet_face, .. } = self;
        let empty = |_| {
            let one = Brep {
                tolerance,
                bodies: 1,
                shells: Vec::new(),
                vertices: Vec::new(),
                edges: Vec::new(),
                faces: Vec::new(),
                demoted: 0,
                demotions: Vec::new(),
                mesh_volume: 0.0,
                facet_face: Vec::new(),
            };
            (one, Vec::new())
        };
        let mut made: Vec<(Brep, Vec<usize>)> = (0..bodies).map(empty).collect();

        // where each shell, face and edge goes: its place in its body
        let mut shell_at = vec![NONE; shells.len()];
        for (s, shell) in watch.watched(shells.iter().enumerate()) {
            if let Some((b, _)) = made.get_mut(shell.body) {
                shell_at[s] = b.shells.len();
                b.shells.push(Shell { body: 0, ..*shell });
            }
        }
        // an edge is the body's whose faces it bounds: both sides of it are of one shell
        let mut edge_at = vec![(NONE, NONE); edges.len()];
        for f in watch.watched(&faces) {
            for &(e, _) in f.loops.iter().flatten() {
                if let Some(at) = edge_at.get_mut(e) {
                    at.0 = f.body;
                }
            }
        }
        let mut vertex_at: HashMap<(usize, usize), usize> = HashMap::default();
        for (e, edge) in watch.watched(edges.into_iter().enumerate()) {
            held.at(e, || 2 * whole + map_bytes(&vertex_at));
            let body = edge_at[e].0;
            let Some((b, _)) = made.get_mut(body) else { continue };
            let mut vertex = |v: usize| {
                *vertex_at.entry((body, v)).or_insert_with(|| {
                    b.vertices.extend(vertices.get(v));
                    b.vertices.len() - 1
                })
            };
            let (start, end) = (vertex(edge.start), vertex(edge.end));
            edge_at[e].1 = b.edges.len();
            b.edges.push(Edge { start, end, curve: edge.curve });
        }
        let mut face_at = vec![(NONE, NONE, NONE); faces.len()];
        for (f, face) in watch.watched(faces.into_iter().enumerate()) {
            let Some((b, _)) = made.get_mut(face.body) else { continue };
            let place = |(e, forward): (usize, bool)| (edge_at.get(e).map_or(NONE, |at| at.1), forward);
            let loops = face.loops.iter().map(|l| l.iter().copied().map(place).collect()).collect();
            face_at[f] = (face.body, b.faces.len(), face.shell);
            b.faces.push(Face { loops, body: 0, shell: shell_at.get(face.shell).copied().unwrap_or(NONE), ..face });
        }
        // a face given up was of one shell, and so are the facets it became
        for d in watch.watched(demotions) {
            let at = |f: &usize| face_at.get(*f).copied().unwrap_or((NONE, NONE, NONE));
            let body = d.faces.first().map_or(NONE, |f| at(f).0);
            if let Some((b, _)) = made.get_mut(body) {
                b.demotions.push(Demotion { faces: d.faces.iter().map(|f| at(f).1).collect(), ..d });
                b.demoted += 1;
            }
        }

        // each body's facets, and the volume of each shell as the mesh gives it, which may be either way round
        let mut around: Vec<Option<(V3, f64)>> = vec![None; shells.len()];
        for (t, &f) in watch.watched(facet_face.iter().enumerate()) {
            let Some(&(body, face, shell)) = face_at.get(f) else { continue };
            let (Some((b, facets)), Some(sum)) = (made.get_mut(body), around.get_mut(shell)) else { continue };
            facets.push(t);
            b.facet_face.push(face);
            let [p, q, r] = [0, 1, 2].map(|k| mesh.corner(t, k));
            let (o, volume) = sum.get_or_insert((p, 0.0));
            *volume += dot(sub(p, *o), cross(sub(q, *o), sub(r, *o))) / 6.0;
        }
        // (an open sheet encloses nothing)
        for (shell, sum) in watch.watched(shells.iter().zip(&around)).filter(|(shell, _)| shell.open.is_none()) {
            if let (Some((b, _)), Some((_, volume))) = (made.get_mut(shell.body), sum) {
                b.mesh_volume += if shell.void { -volume.abs() } else { volume.abs() };
            }
        }
        held.set(made.iter().map(|(b, facets)| brep_bytes(b) + vec_bytes(facets)).sum());
        watch.check()?;
        Ok(made)
    }
}
