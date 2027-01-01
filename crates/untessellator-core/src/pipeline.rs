//! THE FLOW: from a mesh to its measured painting, every step in order ([`untessellate`]). Each step is one call,
//! numbered as the step log numbers it: the watch's `progress` is told each step as it ends ([`Progress::Step`]: what
//! it did, and how long it took by the caller's clock when the watch has one, [`Watch::with_clock`]). The painter's
//! own stages (step 4) are numbered on inside painting/ (`4.1` ..), each pass of its game too (`4.2.<pass>`).
//!
//! 1. The tolerances read from the mesh's bends, each the caller did not give (bends.rs).
//! 2. The tolerance game, unless the point tolerance was given: both widened while trial regions hold more
//!    (painting::calibrate).
//! 3. A solid asked for: the mesh checked as one, refused when it is none (brep.rs).
//! 4. The regions: each a surface and the facets it holds (painting::surfaces_set).
//! 5. The painting: each facet given to one group (painting::painted).
//! 6. The measurement: each group's deviation from its surface (measurements::measure).
//!
//! A solid of several bodies painted body by body ([`Options::bodies`]) has two steps more, round the others:
//!
//! 0. The bodies: each one's facets (brep::bodies), then a step a body (`0.1` ..) round its own steps 1 to 6, on
//!    its facets alone.
//! 7. The bodies' paintings joined into one of the whole mesh, and measured as one.
//!
//! The NG flow ([`Flow::Ng`]) keeps the steps and their numbers but plays no tolerance game (2) and reads its regions (4)
//! by the NG loop alone (painting::surfaces_ng), seeded from the facets grouped by likeness: no planes found first, no passes.
//! Asked for ([`Options::extrusions`]), it first reads the faces that are linear extrusions (`4.0`, painting::extrusions): their
//! facets are held, the loop reads the others' regions, and the painting (5) takes both.
//!
//! [`Progress::Step`]: super::watch::Progress::Step

use super::bends::{self, Bends};
use super::brep::{Apart, Brep, Check, Checked};
use super::measurements::{self, Deviation};
use super::mesh::Mesh;
use super::painting::{self, Region, Settings};
use super::painting::{Painted, type_counts};
use super::watch::{Error, Holder, Watch};

/// Which flow reads the regions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    /// The tolerance game, plane detection, then the game's passes (painting::surfaces_set).
    #[cfg(feature = "classic")]
    Classic,
    /// The NG walk from each facet no region has, the best group of facets alike first (painting::surfaces_ng). Experimental. Of the
    /// settings only the face tolerance and `overlap` count.
    #[default]
    Ng,
}

/// What the caller asks of the flow.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options<'a> {
    /// The point tolerance (model units); None: read from the mesh (steps 1 and 2).
    pub tol: Option<f64>,
    /// How the regions are read; its `face_tol` the face tolerance, None: read from the mesh (step 1).
    pub settings: Settings,
    /// A solid is asked for: the mesh must be one (step 3).
    pub solid: bool,
    /// The flow that reads the regions.
    pub flow: Flow,
    /// Edges of the mesh no walk of the NG flow steps across (painting::Barriers, made for the mesh given); None: every
    /// edge is open. The classic flow reads none.
    pub barriers: Option<&'a painting::Barriers>,
    /// Each body of a solid of several painted on its own ([`untessellate`]): by default the mesh is painted whole.
    pub bodies: bool,
    /// The freeform faces, those bent both ways as no elementary surface is, are read from the facets before the NG flow
    /// paints the others (painting::patches); by default none is, and such a face is painted in the many pieces elementary
    /// surfaces hold. The classic flow reads none.
    pub patches: bool,
    /// The faces that are linear extrusions of a profile no line or arc is read from the facets before the NG flow paints
    /// the others (painting::extrusions); by default none is, and such a face is painted in the strips a plane or a
    /// cylinder holds. The classic flow reads none.
    pub extrusions: bool,
}

/// What the flow made.
pub struct Untessellated {
    /// The mesh, at the tolerance the flow settled on.
    pub mesh: Mesh,
    /// The settings the regions were read with (the face tolerance's floor the flow's).
    pub settings: Settings,
    /// The mesh's bends, when step 1 read them (a tolerance not given).
    pub bends: Option<Bends>,
    /// Too few chords of curves to read the tolerances from: step 1 read none.
    pub no_chords: bool,
    pub regions: Vec<Region>,
    pub painted: Painted,
    /// The painting measured. Of bodies painted apart, the bodies' own measurements put together: each group's and
    /// facet's deviation x its own body's diagonal and judged by its body's tolerance, the shares by the bodies'
    /// areas, the worst of the bodies' worst, the RMS of theirs by the area on surfaces.
    pub deviation: Deviation,
    /// The bodies painted apart ([`Options::bodies`]), in the solid's order; none when the mesh was painted whole.
    pub bodies: Vec<BodyPainted>,
}

/// One body of a solid of several, painted on its own: where it lies in the whole painting, and what it was painted
/// with.
pub struct BodyPainted {
    /// Its facets alone, the mesh it was painted as, at its own tolerance: facet `i` the whole mesh's `facets[i]`.
    pub mesh: Mesh,
    /// Its facets in the mesh, ascending.
    pub facets: Vec<usize>,
    /// It is an open sheet, no solid.
    pub sheet: bool,
    /// Its own box's diagonal, which its tolerance is a fraction of.
    pub diagonal: f64,
    /// The point tolerance it was painted at (model units), and that x its diagonal.
    pub tol: f64,
    pub on_rel: f64,
    /// The settings its regions were read with (the face tolerance's floor the flow's, read from its own bends).
    pub settings: Settings,
    /// Its bends, when step 1 read them, and whether they had too few chords to read the tolerances from.
    pub bends: Option<Bends>,
    pub no_chords: bool,
    /// Its regions' place among the whole's, and its groups' (`Painted::groups`).
    pub regions: std::ops::Range<usize>,
    pub groups: std::ops::Range<usize>,
    /// Measured alone: its farthest painted corner and the RMS of its corners' distances, x its own diagonal, and the
    /// shares of its own area ([`Deviation`]'s).
    pub worst_rel: f64,
    pub rms_rel: f64,
    pub share: [f64; 4],
    /// Its facets' area, the area of its groups on surfaces (which its RMS is of), and how many regions it was
    /// painted from (`Painted::fills`).
    pub area: f64,
    pub surfaced: f64,
    pub fills: usize,
}

impl BodyPainted {
    /// Its tolerances as a reader says them.
    pub fn tolerances(&self) -> String {
        said(self.tol, self.on_rel, &self.settings)
    }

    /// Those of the mesh's facets `facets` that are its own, each as its own mesh numbers it, in their order.
    pub fn own(&self, facets: &[usize], watch: &Watch) -> Vec<usize> {
        watch.watched(facets).filter_map(|t| self.facets.binary_search(t).ok()).collect()
    }
}

/// The tolerances as a reader says them.
pub fn tolerances(mesh: &Mesh, settings: &Settings) -> String {
    said(mesh.exact(), mesh.on_rel, settings)
}

fn said(exact: f64, on_rel: f64, settings: &Settings) -> String {
    let face = match (settings.face_tol, settings.face_floor) {
        (Some(f), _) => format!("{f:.3e}"),
        (None, Some(f)) => format!("each chord's own sag, at least {f:.3e}"),
        (None, None) => "each chord's own sag".to_string(),
    };
    format!("point {exact:.3e} ({on_rel:.1e} x the diagonal), face {face}")
}

/// THE FLOW (see the module): `mesh` painted as `options` asks, every step told to `watch`, every surface fitted
/// recorded in `trace`.
///
/// With [`Options::bodies`], a mesh that is a solid of several bodies (brep::bodies: the ones a solid built of it
/// has) is painted body by body (step 0): each body's facets a mesh of their own, taken through steps 1 to 6 with
/// its own diagonal, so its own tolerances, then the paintings joined into one of the whole mesh (step 7), the
/// groups numbered body after body and each judged by its own body's tolerance, x its own body's diagonal: a small
/// body beside a large one is painted and measured as the part it is. A mesh in one piece, of one body, or no
/// solid, is painted whole.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota; Error::Refused for a tolerance
/// the mesh cannot take, or ("no solid: ..") a solid asked of a mesh that is none.
pub fn untessellate(mesh: Mesh, options: &Options, watch: &Watch) -> Result<Untessellated, Error> {
    let mut solid = false;
    if options.bodies && !super::brep::in_one_piece(&mesh, watch) {
        watch.check()?;
        let told = super::brep::bodies_watched(&mesh, watch)?;
        solid = told.refused.is_none();
        if solid && told.count > 1 {
            return apart(mesh, &told, options, watch);
        }
    }
    whole(mesh, options, solid, watch)
}

/// The bytes a painting's groups and owners take, and the regions' facets.
fn painting_bytes(painted: &Painted, regions: &[Region]) -> usize {
    let groups: usize =
        painted.groups.iter().map(|g| size_of_val(g) + g.tris.len() * size_of::<usize>() + g.patch.as_ref().map_or(0, |n| n.bytes())).sum();
    let held: usize = regions.iter().map(|r| size_of_val(r) + (r.support.len() + r.cloud.len()) * size_of::<usize>()).sum();
    groups + painted.owner.len() * size_of::<i64>() + held
}

/// What a painting of bodies apart holds: the mesh, the bodies' own meshes and facets, the measurement's tables by
/// corner and by facet, the groups and the regions.
fn apart_bytes(mesh: &Mesh, bodies: &[BodyPainted], painted: &Painted, regions: &[Region]) -> usize {
    let lists: usize = bodies.iter().map(|b| size_of_val(b) + b.facets.len() * size_of::<usize>() + b.mesh.bytes()).sum();
    mesh.bytes() + lists + mesh.count.saturating_mul(3 * size_of::<f32>() + size_of::<f64>()) + painting_bytes(painted, regions)
}

/// One body of a solid painted on its own: the facets `facets` of `mesh`, a mesh of their own in their order, taken
/// through steps 1 to 6 as `options` asks, its barriers those of the whole mesh's between the body's facets, a
/// tolerance given the most the body can take where it is too small for it.
fn alone(mesh: &Mesh, facets: &[usize], options: &Options, watch: &Watch) -> Result<Untessellated, Error> {
    let mut positions: Vec<f64> = Vec::with_capacity(facets.len() * 9);
    for &t in watch.watched(facets) {
        positions.extend_from_slice(mesh.positions.get(t * 9..t * 9 + 9).unwrap_or(&[]));
    }
    watch.check()?;
    let part = Mesh::part(positions, watch)?;
    let barriers = match options.barriers {
        Some(b) => Some(b.within(mesh, &part, facets, watch)?),
        None => None,
    };
    let tol = options.tol.map(|t| t.min(measurements::MAX_TOL * part.diagonal));
    let own = Options { tol, barriers: barriers.as_ref(), bodies: false, ..*options };
    whole(part, &own, true, watch)
}

/// One body's painting of its own mesh (its facets numbered as the body's), to be laid into the whole's ([`put`]):
/// its regions, its groups and their measurement, as painting::painted and measurements::measure give them of the
/// body's mesh.
pub struct Piece {
    pub regions: Vec<Region>,
    pub painted: Painted,
    pub deviation: Deviation,
}

/// Where a body's painting was laid in the whole's (`lay`): its regions and groups there, its facets' area, and the
/// area of its groups on surfaces.
struct Laid {
    regions: std::ops::Range<usize>,
    groups: std::ops::Range<usize>,
    area: f64,
    surfaced: f64,
}

/// The painting `piece` of a body (its facets the mesh's `facets`) laid into the whole's, in place of the regions
/// and groups at `place` (a body not laid before: empty, at the end): its regions' and groups' facets the mesh's,
/// its groups numbered from the place's first and each judged by the body's tolerance `exact` where it has none of
/// its own, its facets' owners and deviations written over. The groups after the place are numbered anew, and their
/// facets' owners with them.
#[allow(clippy::too_many_arguments, reason = "the whole painting's parts, borrowed apart from its bodies")]
fn lay(
    mesh: &Mesh,
    regions: &mut Vec<Region>,
    painted: &mut Painted,
    deviation: &mut Deviation,
    facets: &[usize],
    place: (std::ops::Range<usize>, std::ops::Range<usize>),
    piece: Piece,
    exact: f64,
    watch: &Watch,
) -> Laid {
    let at = |local: &[usize]| -> Vec<usize> { local.iter().filter_map(|&l| facets.get(l).copied()).collect() };
    let area = |t: usize| mesh.areas.get(t).copied().unwrap_or(0.0);
    // a place past the end is the end
    let within = |r: &std::ops::Range<usize>, len: usize| {
        let end = r.end.min(len);
        r.start.min(end)..end
    };
    let (old_regions, old_groups) = (within(&place.0, regions.len()), within(&place.1, painted.groups.len()));
    let mut new_regions = Vec::with_capacity(piece.regions.len());
    for r in watch.watched(piece.regions) {
        new_regions.push(Region { support: at(&r.support), cloud: at(&r.cloud), ..r });
    }
    let laid_regions = old_regions.start..old_regions.start + new_regions.len();
    regions.splice(old_regions, new_regions);
    // the area of its groups on surfaces, which its RMS is of
    let mut surfaced = 0.0;
    let mut new_groups = Vec::with_capacity(piece.painted.groups.len());
    for g in watch.watched(piece.painted.groups) {
        let (id, tris) = (old_groups.start + new_groups.len(), at(&g.tris));
        if g.surface.is_some() || g.patch.is_some() {
            surfaced += tris.iter().map(|&t| area(t)).sum::<f64>();
        }
        // a group judged by its mesh's tolerance is judged by its body's
        new_groups.push(painting::Group { id, tris, tol: g.tol.or(Some(exact)), ..g });
    }
    let laid_groups = old_groups.start..old_groups.start + new_groups.len();
    let moved = laid_groups.end != old_groups.end && old_groups.end < painted.groups.len();
    let measured = within(&old_groups, deviation.groups.len());
    painted.groups.splice(old_groups.clone(), new_groups);
    deviation.groups.splice(measured, piece.deviation.groups);
    if moved {
        for (i, g) in watch.watched(painted.groups.iter_mut().enumerate().skip(laid_groups.end)) {
            g.id = i;
        }
        let (from, to) = (old_groups.end as i64, laid_groups.end as i64);
        for o in watch.watched(painted.owner.iter_mut()) {
            if *o >= from {
                *o += to - from;
            }
        }
    }
    // its facets: each one's group, and its measurement, every number as the body's own (x its own diagonal, judged
    // by its own tolerance)
    let mut own_area = 0.0;
    for (l, &t) in watch.watched(facets.iter().enumerate()) {
        if let (Some(&o), Some(owner)) = (piece.painted.owner.get(l), painted.owner.get_mut(t)) {
            *owner = if o < 0 { -1 } else { laid_groups.start as i64 + o };
        }
        if let (Some(to), Some(from)) = (deviation.levels.get_mut(t * 3..t * 3 + 3), piece.deviation.levels.get(l * 3..l * 3 + 3)) {
            to.copy_from_slice(from);
        }
        if let (Some(to), Some(&from)) = (deviation.triangle.get_mut(t), piece.deviation.triangle.get(l)) {
            *to = from;
        }
        own_area += area(t);
    }
    Laid { regions: laid_regions, groups: laid_groups, area: own_area, surfaced }
}

/// The whole's numbers put together of the bodies' own (step 7): the mesh at the widest of the bodies' tolerances;
/// the measurement's shares each by its body's area (a facet of no body is on no surface), the worst of the bodies'
/// worst, the RMS of theirs by the area on surfaces; the regions the painting was made from and the facets no group
/// holds counted; the face tolerance's floor the largest of the bodies' (where no face tolerance was given). What is
/// held from here is the whole mesh, the bodies' own and the painting.
fn joined(u: &mut Untessellated, watch: &Watch) -> Result<(), Error> {
    let (mut widest, mut floor) = (0.0f64, None::<f64>);
    // the squares of the bodies' RMS summed by the area they are of, and that area
    let (mut sq, mut sq_area) = (0.0f64, 0.0f64);
    let deviation = &mut u.deviation;
    (deviation.share, deviation.worst_rel, u.painted.fills) = ([0.0; 4], 0.0, 0);
    for b in watch.watched(&u.bodies) {
        for (s, own) in deviation.share.iter_mut().zip(b.share) {
            *s += own * b.area;
        }
        deviation.worst_rel = deviation.worst_rel.max(b.worst_rel);
        if b.rms_rel.is_finite() {
            sq += b.rms_rel * b.rms_rel * b.surfaced;
            sq_area += b.surfaced;
        }
        widest = widest.max(b.tol);
        if let Some(f) = b.settings.face_floor {
            floor = Some(floor.map_or(f, |g| g.max(f)));
        }
        u.painted.fills += b.fills;
    }
    u.painted.unpainted = watch.watched(&u.painted.owner).filter(|&&o| o < 0).count();
    let total: f64 = watch.watched(&u.mesh.areas).sum();
    deviation.share[3] += (total - deviation.share.iter().sum::<f64>()).max(0.0);
    if total > 0.0 {
        for s in &mut deviation.share {
            *s /= total;
        }
    }
    deviation.rms_rel = if sq_area > 0.0 { (sq / sq_area).sqrt() } else { f64::NAN };
    u.mesh.set_tolerance(widest)?;
    u.settings.face_floor = floor.filter(|_| u.settings.face_tol.is_none());
    watch.hold(Holder::Mesh, u.mesh.bytes() + u.bodies.iter().map(|b| b.mesh.bytes()).sum::<usize>())?;
    watch.hold(Holder::Regions, 0)?;
    watch.hold(Holder::Painting, painting_bytes(&u.painted, &[]))?;
    watch.check()
}

/// What step 7 says of the paintings joined.
fn joined_said(u: &Untessellated) -> String {
    format!(
        "{} groups of {} bodies, {} facets unpainted; deviation (x each body's diagonal) worst {:.1e}, RMS {:.1e}; area on its surface {:.1}%; {}",
        u.painted.groups.len(),
        u.bodies.len(),
        u.painted.unpainted,
        u.deviation.worst_rel,
        u.deviation.rms_rel,
        100.0 * u.deviation.share[0],
        tolerances(&u.mesh, &u.settings)
    )
}

/// A solid's bodies painted one by one and their paintings joined ([`untessellate`]). `told`: the mesh's bodies,
/// several, of a solid.
fn apart(mesh: Mesh, told: &super::brep::Bodies, options: &Options, watch: &Watch) -> Result<Untessellated, Error> {
    // 0. The bodies: each one's facets
    let step = watch.begin("0", "bodies");
    let mut kept = watch.charge("the bodies painted apart");
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); told.count];
    for (t, &b) in watch.watched(told.of.iter().enumerate()) {
        if let Some(m) = members.get_mut(b) {
            m.push(t);
        }
    }
    let lists = |members: &[Vec<usize>]| members.iter().map(|m| size_of_val(m) + m.len() * size_of::<usize>()).sum::<usize>();
    if kept.set(mesh.bytes() + lists(&members)) {
        watch.check()?;
    }
    watch.check()?;
    step.done(|| {
        let sizes: Vec<String> = members.iter().take(8).map(|m| m.len().to_string()).collect();
        format!("{} bodies, of {}{} facets", members.len(), sizes.join(", "), if members.len() > 8 { ", .." } else { "" })
    });

    // the whole's measurement, put together of the bodies' own: its tables by corner and by facet
    let measured = mesh.count.saturating_mul(3 * size_of::<f32>() + size_of::<f64>());
    if kept.set(mesh.bytes() + lists(&members) + measured) {
        watch.check()?;
    }
    let mut u = Untessellated {
        settings: options.settings,
        bends: None,
        no_chords: false,
        regions: Vec::new(),
        painted: Painted { owner: vec![-1; mesh.count], ..Painted::default() },
        deviation: Deviation {
            levels: vec![measurements::NO_LEVEL as f32; mesh.count * 3],
            triangle: vec![f64::NAN; mesh.count],
            groups: Vec::new(),
            share: [0.0; 4],
            worst_rel: 0.0,
            rms_rel: f64::NAN,
        },
        bodies: Vec::with_capacity(members.len()),
        mesh,
    };
    for (k, facets) in members.into_iter().enumerate() {
        let step = watch.begin(format!("0.{}", k + 1), "body");
        let done = alone(&u.mesh, &facets, options, watch)?;

        // its regions, its groups and its measurement into the whole's, their facets the mesh's
        let (fills, worst_rel, rms_rel, share) = (done.painted.fills, done.deviation.worst_rel, done.deviation.rms_rel, done.deviation.share);
        let place = (u.regions.len()..u.regions.len(), u.painted.groups.len()..u.painted.groups.len());
        let piece = Piece { regions: done.regions, painted: done.painted, deviation: done.deviation };
        let laid = lay(&u.mesh, &mut u.regions, &mut u.painted, &mut u.deviation, &facets, place, piece, done.mesh.exact(), watch);
        watch.check()?;
        let body = BodyPainted {
            facets,
            sheet: k + told.sheets >= told.count,
            diagonal: done.mesh.diagonal,
            tol: done.mesh.exact(),
            on_rel: done.mesh.on_rel,
            mesh: done.mesh,
            settings: done.settings,
            bends: done.bends,
            no_chords: done.no_chords,
            regions: laid.regions,
            groups: laid.groups,
            worst_rel,
            rms_rel,
            share,
            area: laid.area,
            surfaced: laid.surfaced,
            fills,
        };
        step.done(|| format!("{} facets, {} groups: {}", body.facets.len(), body.groups.len(), body.tolerances()));
        u.bodies.push(body);
        if kept.set(apart_bytes(&u.mesh, &u.bodies, &u.painted, &u.regions)) {
            watch.check()?;
        }
    }

    // 7. The paintings joined: one of the whole mesh
    let step = watch.begin("7", "bodies joined");
    drop(kept);
    joined(&mut u, watch)?;
    step.done(|| joined_said(&u));
    u.no_chords = u.bodies.iter().all(|b| b.no_chords);
    Ok(u)
}

/// One body of a painting of bodies apart ([`Untessellated::bodies`]) painted anew, as `options` asks (its
/// tolerances: the body's, each read from the body where none is given; its barriers made for the whole mesh), the
/// other bodies' paintings kept as they are: the body painted ([`anew`]), then its painting laid in place of the one
/// it had ([`with`]). `body`: its place in `bodies`.
///
/// # Errors
/// As [`untessellate`]; Error::Refused for a body the painting has not. On an error the painting is gone: a caller
/// that keeps it through a refusal calls [`anew`] and [`with`] itself.
pub fn repaint(u: Untessellated, body: usize, options: &Options, watch: &Watch) -> Result<Untessellated, Error> {
    let painted = anew(&u, body, options, watch)?;
    with(u, painted, watch)
}

/// A body painted anew ([`anew`]): its place in the bodies, its own mesh at the tolerance it was painted at, what it
/// was painted with, and its painting.
pub struct Anew {
    body: usize,
    mesh: Mesh,
    settings: Settings,
    bends: Option<Bends>,
    no_chords: bool,
    piece: Piece,
}

/// The body `body` of the painting `u` painted anew, as `options` asks ([`repaint`]): its facets taken through steps
/// 1 to 6 as [`untessellate`] takes them (inside step 0.n, the body's). The painting itself is left as it is.
///
/// # Errors
/// As [`untessellate`]; Error::Refused for a body the painting has not.
pub fn anew(u: &Untessellated, body: usize, options: &Options, watch: &Watch) -> Result<Anew, Error> {
    let Some(b) = u.bodies.get(body) else { return Err(no_body(body, u.bodies.len())) };
    // the painting it is of is held meanwhile
    let mut kept = watch.charge("the bodies painted apart");
    if kept.set(apart_bytes(&u.mesh, &u.bodies, &u.painted, &u.regions)) {
        watch.check()?;
    }
    let step = watch.begin(format!("0.{}", body + 1), "body");
    let done = alone(&u.mesh, &b.facets, options, watch)?;
    step.done(|| format!("{} facets, {} groups: {}", b.facets.len(), done.painted.groups.len(), tolerances(&done.mesh, &done.settings)));
    let piece = Piece { regions: done.regions, painted: done.painted, deviation: done.deviation };
    Ok(Anew { body, mesh: done.mesh, settings: done.settings, bends: done.bends, no_chords: done.no_chords, piece })
}

/// The painting `u` with one body's painting made anew ([`anew`], of this painting): laid in place of the one the
/// body had, the body's tolerances those it was painted at now, and the whole's numbers put together again (step 7).
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota; Error::Refused for a body the
/// painting has not. On an error the painting is gone.
pub fn with(mut u: Untessellated, painted: Anew, watch: &Watch) -> Result<Untessellated, Error> {
    let step = watch.begin("7", "bodies joined");
    let mut kept = watch.charge("the bodies painted apart");
    if kept.set(apart_bytes(&u.mesh, &u.bodies, &u.painted, &u.regions)) {
        watch.check()?;
    }
    let Anew { body, mesh, settings, bends, no_chords, piece } = painted;
    let Some(b) = u.bodies.get_mut(body) else { return Err(no_body(body, u.bodies.len())) };
    (b.diagonal, b.tol, b.on_rel) = (mesh.diagonal, mesh.exact(), mesh.on_rel);
    (b.mesh, b.settings, b.bends, b.no_chords) = (mesh, settings, bends, no_chords);
    let mut u = replaced(u, body, piece, watch)?;
    drop(kept);
    joined(&mut u, watch)?;
    u.no_chords = u.bodies.iter().all(|b| b.no_chords);
    step.done(|| joined_said(&u));
    Ok(u)
}

/// One body's painting of a painting of bodies apart replaced with `piece`, a painting of the body's own mesh
/// (`bodies[body].mesh`) made elsewhere (by hand, say), the other bodies' kept as they are, and the whole's numbers
/// put together again: the body keeps its mesh and its tolerances, by which the piece was measured.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota; Error::Refused for a body the
/// painting has not. On an error the painting is gone.
pub fn put(u: Untessellated, body: usize, piece: Piece, watch: &Watch) -> Result<Untessellated, Error> {
    let mut kept = watch.charge("the bodies painted apart");
    if kept.set(apart_bytes(&u.mesh, &u.bodies, &u.painted, &u.regions) + painting_bytes(&piece.painted, &piece.regions)) {
        watch.check()?;
    }
    let mut u = replaced(u, body, piece, watch)?;
    drop(kept);
    joined(&mut u, watch)?;
    Ok(u)
}

/// A body of a painting of bodies apart as told, before it is painted ([`unpainted`]): its facets in the mesh,
/// ascending, its tolerance x its own diagonal, and the settings its regions are read with.
pub struct Told {
    pub facets: Vec<usize>,
    pub on_rel: f64,
    pub settings: Settings,
}

/// A painting of bodies apart with nothing painted, its bodies and their tolerances those told (a painting kept
/// somewhere, say) instead of read from the mesh: each body's painting is then laid in with [`put`].
///
/// # Errors
/// Error::Refused for bodies that are not the mesh's facets each once, or a tolerance a mesh cannot take;
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn unpainted(mesh: Mesh, settings: Settings, bodies: Vec<Told>, watch: &Watch) -> Result<Untessellated, Error> {
    let mut kept = watch.charge("the bodies painted apart");
    let lists: usize = bodies.iter().map(|b| size_of_val(b) + size_of_val(&b.facets[..])).sum();
    // the measurement's tables, the owners, and the facets seen
    let tables = mesh.count.saturating_mul(3 * size_of::<f32>() + size_of::<f64>() + size_of::<i64>() + size_of::<bool>());
    if kept.set(mesh.bytes() + lists + tables) {
        watch.check()?;
    }
    let mut seen = vec![false; mesh.count];
    let mut left = mesh.count;
    let mut u = Untessellated {
        settings,
        bends: None,
        no_chords: false,
        regions: Vec::new(),
        painted: Painted { owner: vec![-1; mesh.count], unpainted: mesh.count, ..Painted::default() },
        deviation: Deviation {
            levels: vec![measurements::NO_LEVEL as f32; mesh.count * 3],
            triangle: vec![f64::NAN; mesh.count],
            groups: Vec::new(),
            share: [0.0; 4],
            worst_rel: 0.0,
            rms_rel: f64::NAN,
        },
        bodies: Vec::with_capacity(bodies.len()),
        mesh,
    };
    // the open sheets are the last of the mesh's bodies, as the telling has them
    let solids = bodies.len().saturating_sub(super::brep::bodies_watched(&u.mesh, watch)?.sheets);
    for (k, Told { facets, on_rel, settings }) in watch.watched(bodies.into_iter().enumerate()) {
        let mut positions: Vec<f64> = Vec::with_capacity(facets.len().min(u.mesh.count) * 9);
        let mut last = None;
        for &t in watch.watched(&facets) {
            let (Some(corners), Some(s)) = (u.mesh.positions.get(t.saturating_mul(9)..t.saturating_mul(9).saturating_add(9)), seen.get_mut(t)) else {
                return Err(Error::Refused(format!("a body's facet {t}: the mesh has {}", u.mesh.count)));
            };
            if *s || last.is_some_and(|l| l >= t) {
                return Err(Error::Refused(format!("facet {t} twice among the bodies, or out of order")));
            }
            (*s, last) = (true, Some(t));
            left = left.saturating_sub(1);
            positions.extend_from_slice(corners);
        }
        watch.check()?;
        let mut own = Mesh::part(positions, watch)?;
        if !(on_rel.is_finite() && on_rel > 0.0 && on_rel <= measurements::MAX_TOL) {
            return Err(Error::Refused(format!("a body's tolerance {on_rel} x its diagonal")));
        }
        own.on_rel = on_rel;
        let area = watch.watched(&own.areas).sum();
        u.bodies.push(BodyPainted {
            facets,
            sheet: k >= solids,
            diagonal: own.diagonal,
            tol: own.exact(),
            on_rel,
            mesh: own,
            settings,
            bends: None,
            no_chords: false,
            regions: 0..0,
            groups: 0..0,
            worst_rel: 0.0,
            rms_rel: f64::NAN,
            share: [0.0; 4],
            area,
            surfaced: 0.0,
            fills: 0,
        });
        if kept.set(apart_bytes(&u.mesh, &u.bodies, &u.painted, &u.regions)) {
            watch.check()?;
        }
    }
    watch.check()?;
    if left > 0 {
        return Err(Error::Refused(format!("{left} facets in no body")));
    }
    Ok(u)
}

fn no_body(body: usize, of: usize) -> Error {
    Error::Refused(format!("no body {} to paint: the painting is of {of}", body + 1))
}

/// [`put`], before the whole's numbers are put together: the piece laid in the body's place, the body's and the
/// later bodies' places told.
fn replaced(mut u: Untessellated, body: usize, piece: Piece, watch: &Watch) -> Result<Untessellated, Error> {
    let Some(b) = u.bodies.get(body) else { return Err(no_body(body, u.bodies.len())) };
    let (fills, worst_rel, rms_rel, share) = (piece.painted.fills, piece.deviation.worst_rel, piece.deviation.rms_rel, piece.deviation.share);
    let (old_regions, old_groups) = (b.regions.clone(), b.groups.clone());
    let laid =
        lay(&u.mesh, &mut u.regions, &mut u.painted, &mut u.deviation, &b.facets, (old_regions.clone(), old_groups.clone()), piece, b.tol, watch);
    watch.check()?;
    // the bodies after it lie as much farther on, or nearer
    let moved = |r: &std::ops::Range<usize>, old: &std::ops::Range<usize>, new: &std::ops::Range<usize>| {
        (r.start + new.end).saturating_sub(old.end)..(r.end + new.end).saturating_sub(old.end)
    };
    for later in watch.watched(u.bodies.iter_mut().skip(body + 1)) {
        (later.regions, later.groups) = (moved(&later.regions, &old_regions, &laid.regions), moved(&later.groups, &old_groups, &laid.groups));
    }
    if let Some(b) = u.bodies.get_mut(body) {
        (b.regions, b.groups, b.area, b.surfaced) = (laid.regions, laid.groups, laid.area, laid.surfaced);
        (b.fills, b.worst_rel, b.rms_rel, b.share) = (fills, worst_rel, rms_rel, share);
    }
    watch.check()?;
    Ok(u)
}

/// The solid of a painting [`untessellate`] made (brep.rs). Of bodies painted apart (`bodies`, not empty), each
/// body's solid is built on its own, of its own mesh at its own tolerance, and the solids put together
/// (brep::build_apart), so a body is built as it was painted: as the part it is. Where a body alone is refused (its
/// facets no solid by its own size's measure), the mesh is built whole, as one painted whole is, and the refusal is
/// given with the solid.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota; Error::Refused for what the
/// builder refuses of the whole mesh.
pub fn solid(mesh: &Mesh, painted: &Painted, bodies: &[BodyPainted], watch: &Watch) -> Result<(Brep, Option<String>), Error> {
    if bodies.is_empty() {
        return super::brep::build_watched(mesh, painted, watch).map(|b| (b, None));
    }
    match super::brep::build_apart(painted, &to_build(mesh, bodies), watch) {
        Ok(b) => Ok((b, None)),
        Err(Error::Refused(why)) => super::brep::build_watched(mesh, painted, watch).map(|b| (b, Some(why))),
        Err(e) => Err(e),
    }
}

/// The bodies painted apart, each to be built on its own: those of `mesh`.
fn to_build<'a>(mesh: &'a Mesh, bodies: &'a [BodyPainted]) -> Vec<Apart<'a>> {
    bodies.iter().map(|b| Apart { mesh: &b.mesh, facets: &b.facets, sheet: b.sheet.then_some(mesh), groups: b.groups.clone() }).collect()
}

/// [`solid`], checked, as step 8 of the flow, "B-rep check": the solid built and judged in memory round by round,
/// the faces on surfaces it blames given up while they take at most `budget` of the mesh's area (each body's, built
/// apart; [`brep::build_checked`](super::brep::build_checked)). Each round is a sub-step ("8.1", ...) saying what the
/// judge found and how many faces were given up; the step's end says how many rounds, the faces given up by the
/// check and their share of the area, and why it ended.
///
/// # Errors
/// As [`solid`].
pub fn solid_checked(
    mesh: &Mesh,
    painted: &Painted,
    bodies: &[BodyPainted],
    budget: f64,
    watch: &Watch,
) -> Result<(Brep, Option<String>, Checked), Error> {
    let step = watch.begin("8", "B-rep check");
    let check = Check::new(budget, "8");
    let built = if bodies.is_empty() {
        super::brep::build_checked(mesh, painted, &check, watch).map(|(b, c)| (b, None, c))
    } else {
        match super::brep::build_apart_checked(painted, &to_build(mesh, bodies), &check, watch) {
            Ok((b, c)) => Ok((b, None, c)),
            Err(Error::Refused(why)) => super::brep::build_checked(mesh, painted, &check, watch).map(|(b, c)| (b, Some(why), c)),
            Err(e) => Err(e),
        }
    };
    let (b, whole, c) = built?;
    step.done(|| checked_said(&c));
    Ok((b, whole, c))
}

/// What a check did, as step 8 says it.
fn checked_said(c: &Checked) -> String {
    format!(
        "{} {}, {} {} given up by the check ({:.2}% of the area): {}{}",
        c.rounds,
        if c.rounds == 1 { "round" } else { "rounds" },
        c.given_up,
        if c.given_up == 1 { "face" } else { "faces" },
        100.0 * c.share(),
        c.ended.says(),
        if c.given_up > 0 && !c.kept { "; nothing kept, the solid as first built" } else { "" }
    )
}

/// [`solid_checked`], a solid a body: each body painted apart is built and checked as the part it is, whatever comes
/// of the others (brep::build_each_checked), and stays a solid of its own, at its own tolerance. Where a body alone is
/// refused, the mesh is built and checked whole, and its solid taken apart into its bodies (`Brep::into_bodies`), each
/// told what the check did of the whole.
///
/// # Errors
/// As [`solid`].
pub fn solids_checked(u: &Untessellated, budget: f64, watch: &Watch) -> Result<Vec<super::Reconstruction>, Error> {
    let step = watch.begin("8", "B-rep check");
    let check = Check::new(budget, "8");
    let mut apart: &[BodyPainted] = &u.bodies;
    let mut built = match super::brep::build_each_checked(&u.painted, &to_build(&u.mesh, apart), &check, watch) {
        Err(Error::Refused(_)) => Vec::new(),
        built => built?,
    };
    if built.is_empty() {
        apart = &[];
        built.push(super::brep::build_checked(&u.mesh, &u.painted, &check, watch)?);
    }
    step.done(|| built.iter().map(|(_, c)| *c).reduce(Checked::and).as_ref().map_or(String::new(), checked_said));
    let mut solids = Vec::with_capacity(built.len());
    for (k, (brep, checked)) in built.into_iter().enumerate() {
        let body = apart.get(k);
        let mesh = body.map_or(&u.mesh, |b| &b.mesh);
        for (brep, mut triangles) in brep.into_bodies(mesh, watch)? {
            // its facets as the caller numbered them: a body's own first as the whole mesh does
            for t in watch.watched(&mut triangles) {
                *t = u.mesh.given(body.and_then(|b| b.facets.get(*t).copied()).unwrap_or(*t));
            }
            solids.push(super::Reconstruction { brep, tolerance: mesh.exact(), triangles, checked });
        }
    }
    watch.check()?;
    Ok(solids)
}

/// The face tolerance's floor (painting::Settings::face_floor) step 1 paints `mesh` with, at its point tolerance, where
/// the bends show `floor`; `given`: the caller gave the point tolerance. At least that tolerance.
///
/// The NG walk holds a facet within HOLD_TIMES the point tolerance, and leaves a surface out of its choice for one facet
/// past the face tolerance. With the point tolerance given the two are often the same length: a face tolerance below the
/// hold limit then costs whole faces for one facet between them.
pub fn face_floor(floor: f64, mesh: &Mesh, given: bool, flow: Flow) -> f64 {
    let held = if given && flow == Flow::Ng { painting::HOLD_TIMES } else { 1.0 };
    floor.max(held * mesh.exact())
}

/// The facets the faces `found` hold, as painting::surfaces_ng_over takes them: each one's face, usize::MAX none.
fn held(mesh: &Mesh, found: &[painting::Patched], watch: &Watch) -> Result<Vec<usize>, Error> {
    let mut of = vec![usize::MAX; mesh.count];
    for (i, p) in found.iter().enumerate() {
        for &t in watch.watched(&p.facets) {
            if let Some(o) = of.get_mut(t) {
                *o = i;
            }
        }
    }
    watch.check()?;
    Ok(of)
}

/// The faces of `extrusions` and `patches`, no facet in two: of two that share facets, the larger.
fn disjoint(
    mesh: &Mesh,
    extrusions: Vec<painting::Patched>,
    patches: Vec<painting::Patched>,
    watch: &Watch,
) -> Result<Vec<painting::Patched>, Error> {
    let mut all = extrusions;
    if all.is_empty() {
        return Ok(patches);
    }
    all.extend(patches);
    // (stable: of two as large, the extrusion)
    all.sort_by_key(|p| std::cmp::Reverse(p.facets.len()));
    let mut taken = vec![false; mesh.count];
    all.retain(|p| {
        let free = watch.watched(&p.facets).all(|&t| taken.get(t) == Some(&false));
        if free {
            watch.watched(&p.facets).for_each(|&t| taken[t] = true);
        }
        free
    });
    watch.check()?;
    Ok(all)
}

/// The memory the faces `found` take, with the list of the one that holds each facet of the mesh.
fn taken(mesh: &Mesh, found: &[painting::Patched]) -> usize {
    let of = if found.is_empty() { 0 } else { mesh.count };
    let own = |p: &painting::Patched| size_of_val(p) + p.surface.bytes() + p.facets.len() * size_of::<usize>();
    found.iter().map(own).sum::<usize>() + of * size_of::<usize>()
}

/// Steps 1 to 6 on one mesh ([`untessellate`]). `solid`: the mesh is known to be one (told with its bodies), so
/// step 3 does not check it again.
fn whole(mut mesh: Mesh, options: &Options, solid: bool, watch: &Watch) -> Result<Untessellated, Error> {
    let mut settings = options.settings;
    if let Some(t) = options.tol {
        mesh.set_tolerance(t)?;
    }

    // 1. The tolerances read from the mesh's bends: the point tolerance and the least a facet's midpoints may stray,
    //    each where the caller gave none
    let step = watch.begin("1", "tolerances from the bends");
    let (mut bends, mut no_chords) = (None, false);
    if options.tol.is_none() || settings.face_tol.is_none() {
        let (read, both) = bends::auto_tolerances(&mesh, watch)?;
        bends = Some(read);
        no_chords = both.is_none();
        if let Some((point, floor)) = both {
            if options.tol.is_none() {
                mesh.set_tolerance(point)?;
            }
            if settings.face_tol.is_none() {
                settings.face_floor = Some(face_floor(floor, &mesh, options.tol.is_some(), options.flow));
            }
        }
    }
    step.done(|| match (&bends, no_chords) {
        (None, _) => format!("none read (both given): {}", tolerances(&mesh, &settings)),
        (Some(_), true) => format!("too few chords of curves to read them from: {}", tolerances(&mesh, &settings)),
        (Some(_), false) => tolerances(&mesh, &settings),
    });

    // 2. The tolerance game: both tolerances widened while that lets trial regions hold more (none when the point
    //    tolerance was given)
    let step = watch.begin("2", "tolerance game");
    #[cfg(not(feature = "classic"))]
    let widened: Option<usize> = None;
    #[cfg(feature = "classic")]
    let widened =
        if options.tol.is_none() && options.flow == Flow::Classic { Some(painting::calibrate(&mut mesh, true, &mut settings, watch)?) } else { None };
    step.done(|| match widened {
        None if options.flow == Flow::Ng => format!("not played (the NG flow): {}", tolerances(&mesh, &settings)),
        None => format!("not played (the point tolerance given): {}", tolerances(&mesh, &settings)),
        Some(n) => format!("widened {n} times: {}", tolerances(&mesh, &settings)),
    });

    // 3. A solid asked for: the mesh checked as one before it is painted (an open or non-manifold mesh refused)
    let step = watch.begin("3", "solid check");
    if options.solid && !solid {
        match super::brep::check_watched(&mesh, watch) {
            Err(Error::Refused(why)) => return Err(Error::Refused(format!("no solid: {why}"))),
            r => {
                r?;
            }
        }
    }
    step.done(|| match (options.solid, solid) {
        (true, true) => "the mesh is a solid (told with its bodies)".to_string(),
        (true, false) => "the mesh is a solid".to_string(),
        (false, _) => "no solid asked for".to_string(),
    });

    // 4. The regions: each a surface and the facets it holds (the painter's stages, 4.1 .., in painting/)
    let step = watch.begin("4", "regions");
    let mut kept = watch.charge("the faces read");
    let mut read: Vec<painting::Patched> = Vec::new();
    let regions = match options.flow {
        #[cfg(feature = "classic")]
        Flow::Classic => painting::surfaces_set(&mesh, watch, &settings)?,
        Flow::Ng => {
            let explorer = painting::ExplorerNg { overlap: settings.overlap, barriers: options.barriers };
            if options.extrusions {
                let step = watch.begin("4.0", "linear extrusions");
                read = painting::extrusions(&mesh, options.barriers, watch)?;
                kept.set(taken(&mesh, &read));
                watch.check()?;
                step.done(|| format!("{} extrusions of {} facets", read.len(), read.iter().map(|p| p.facets.len()).sum::<usize>()));
            }
            if options.patches {
                let step = watch.begin("4.0", "freeform faces");
                let patches = painting::patches(&mesh, settings.face_tol(), options.barriers, watch)?;
                let (n, facets) = (patches.len(), patches.iter().map(|p| p.facets.len()).sum::<usize>());
                read = disjoint(&mesh, read, patches, watch)?;
                kept.set(taken(&mesh, &read));
                watch.check()?;
                step.done(|| format!("{n} patches of {facets} facets"));
            }
            if read.is_empty() {
                painting::surfaces_ng(&mesh, settings.face_tol(), explorer, watch)?
            } else {
                painting::surfaces_ng_over(&mesh, settings.face_tol(), explorer, &held(&mesh, &read, watch)?, watch)?
            }
        }
    };
    step.done(|| format!("{} regions", regions.len()));

    // 5. The painting: each facet given to one group, the regions' surfaces as they hold them
    let step = watch.begin("5", "painting");
    let painted = painting::painted_with(&mesh, &regions, &read, watch)?;
    drop((read, kept));
    step.done(|| {
        let c = type_counts(&painted.groups);
        format!(
            "{} groups: {} planes, {} cylinders, {} cones, {} spheres, {} tori, {}{} with no surface; {} facets unpainted",
            painted.groups.len(),
            c[0],
            c[1],
            c[2],
            c[3],
            c[4],
            match painting::extrusion_count(&painted.groups) {
                0 => String::new(),
                n => format!("{n} extrusions, "),
            },
            c[5],
            painted.unpainted
        )
    });

    // 6. The measurement: each group's deviation from its surface, the share of the area on it
    let step = watch.begin("6", "measurement");
    let deviation = measurements::measure(&mesh, &painted, watch);
    watch.check()?;
    step.done(|| {
        format!(
            "deviation (x the diagonal) worst {:.1e}, RMS {:.1e}; area on its surface {:.1}%",
            deviation.worst_rel,
            deviation.rms_rel,
            100.0 * deviation.share[0]
        )
    });

    Ok(Untessellated { mesh, settings, bends, no_chords, regions, painted, deviation, bodies: Vec::new() })
}

/// The flows the tests run: those built, the classic one first.
#[cfg(test)]
pub(super) const FLOWS: &[Flow] = &[
    #[cfg(feature = "classic")]
    Flow::Classic,
    Flow::Ng,
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Where a facet is in two of the faces read, the face with more of them keeps it and the other is left to the painter; of
    /// two as large, the extrusion does.
    #[test]
    fn no_facet_read_is_in_two_faces() {
        let mut flat = Vec::new();
        for i in 0..40 {
            let at = |i: i32, z: f64| {
                let x = f64::from(i);
                [x, f64::from((3.0 * (0.31 * x).sin() + 0.02 * x * x) as f32), z]
            };
            for tri in [[at(i, 0.0), at(i + 1, 0.0), at(i + 1, 9.0)], [at(i, 0.0), at(i + 1, 9.0), at(i, 9.0)]] {
                flat.extend(tri.into_iter().flatten());
            }
        }
        let (mesh, watch) = (Mesh::new(flat).unwrap(), Watch::none());
        let found = painting::extrusions(&mesh, None, &watch).unwrap();
        assert_eq!(found.iter().map(|p| p.facets.len()).collect::<Vec<_>>(), [80]);
        let of = |r: std::ops::Range<usize>, tol: f64| painting::Patched { surface: found[0].surface.clone(), facets: r.collect(), tol };
        // (told apart by their tolerances: 1 an extrusion, 2 a patch)
        let kept = |e: &[std::ops::Range<usize>], p: &[std::ops::Range<usize>]| {
            let [e, p] = [(e, 1.0), (p, 2.0)].map(|(all, tol)| all.iter().map(|r| of(r.clone(), tol)).collect::<Vec<_>>());
            let mut all: Vec<_> = disjoint(&mesh, e, p, &watch).unwrap().iter().map(|p| (p.facets[0], p.facets.len(), p.tol)).collect();
            all.sort_by(|a, b| a.partial_cmp(b).unwrap());
            all
        };
        assert_eq!(kept(&[], &[0..10, 20..30]), [(0, 10, 2.0), (20, 10, 2.0)]);
        assert_eq!(kept(&[0..10, 60..70], &[]), [(0, 10, 1.0), (60, 10, 1.0)]);
        assert_eq!(kept(&[0..10, 60..70], &[5..30, 40..50]), [(5, 25, 2.0), (40, 10, 2.0), (60, 10, 1.0)]);
        assert_eq!(kept(&[0..10, 40..50], &[9..19, 49..59]), [(0, 10, 1.0), (40, 10, 1.0)]);
    }

    /// A unit cube's 12 facets.
    fn cube() -> Mesh {
        let p = |i: usize| [(i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut v = Vec::new();
        for q in quads {
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                for c in t {
                    v.extend_from_slice(&p(c));
                }
            }
        }
        Mesh::new(v).unwrap()
    }

    /// A cube's 12 facets, of side `s` at `o`, facing out, or into it (`inward`: a cavity's shell).
    fn cube_at(o: [f64; 3], s: f64, inward: bool) -> Vec<f64> {
        let mut v: Vec<f64> = cube().positions.chunks(3).flat_map(|c| [o[0] + s * c[0], o[1] + s * c[1], o[2] + s * c[2]]).collect();
        if inward {
            for t in v.chunks_mut(9) {
                for k in 0..3 {
                    t.swap(3 + k, 6 + k);
                }
            }
        }
        v
    }

    /// A cube of side 100 and one of side 1 beside it, painted body by body: each at a tolerance of its own size,
    /// the same fraction of its own diagonal; one painting of the whole mesh, the groups numbered body after body,
    /// each group's and region's facets its body's; the steps 0, each body's 1 to 6 inside its own, then 7; and the
    /// solid built of the painting has the two bodies.
    #[test]
    fn a_solid_of_several_bodies_is_painted_body_by_body() {
        let mut p = cube_at([0.0; 3], 100.0, false);
        p.extend(cube_at([200.0, 0.0, 0.0], 1.0, false));
        for &flow in FLOWS {
            let told = Mutex::new(Vec::new());
            let progress = |p: super::super::watch::Progress<'_>| match p {
                super::super::watch::Progress::Begun { number, .. } => told.lock().unwrap().push(format!("+{number}")),
                super::super::watch::Progress::Step(s) => told.lock().unwrap().push(format!("-{}", s.number)),
                _ => {}
            };
            let never = || false;
            let watch = Watch::new(&never, &progress);
            let done = untessellate(Mesh::new(p.clone()).unwrap(), &Options { bodies: true, flow, ..Options::default() }, &watch).unwrap();
            let [big, small] = &done.bodies[..] else { panic!("{flow:?}: {} bodies", done.bodies.len()) };
            assert_eq!((big.facets.clone(), small.facets.clone()), ((0..12).collect::<Vec<_>>(), (12..24).collect::<Vec<_>>()), "{flow:?}");
            assert!((big.diagonal / small.diagonal - 100.0).abs() < 1e-9 && big.on_rel == small.on_rel, "{flow:?}");
            assert!((big.tol / small.tol - 100.0).abs() < 1e-9, "{flow:?}: {} and {}", big.tol, small.tol);
            // the whole mesh is at the widest of them, or its own least
            assert!(done.mesh.exact() >= big.tol && done.mesh.exact() <= 2.0 * big.tol, "{flow:?}: {}", done.mesh.exact());
            assert_eq!((done.painted.groups.len(), done.painted.unpainted, done.painted.fills), (12, 0, 12), "{flow:?}");
            assert_eq!((big.groups.clone(), small.groups.clone()), (0..6, 6..12), "{flow:?}");
            assert_eq!((big.regions.clone(), small.regions.clone()), (0..6, 6..12), "{flow:?}");
            for b in &done.bodies {
                for (i, g) in done.painted.groups.iter().enumerate().filter(|(i, _)| b.groups.contains(i)) {
                    assert!(g.id == i && g.tris.len() == 2 && g.tris.iter().all(|t| b.facets.contains(t)), "{flow:?}: group {i}");
                    assert!(g.tris.iter().all(|&t| done.painted.owner[t] == i as i64), "{flow:?}: group {i}");
                    // judged by its own body's tolerance, not the whole mesh's
                    assert!(g.tol.is_some_and(|t| t <= 2.5 * b.tol + 1e-12), "{flow:?}: group {i} at {:?} of {}", g.tol, b.tol);
                }
                for r in &done.regions[b.regions.clone()] {
                    assert!(r.support.iter().chain(&r.cloud).all(|t| b.facets.contains(t)), "{flow:?}");
                }
            }
            assert_eq!(type_counts(&done.painted.groups), [12, 0, 0, 0, 0, 0], "{flow:?}");
            // measured as the bodies' own put together: each number x its own body's diagonal
            assert!(done.deviation.share[0] > 0.999 && done.deviation.groups.len() == 12, "{flow:?}");
            assert_eq!((done.deviation.levels.len(), done.deviation.triangle.len()), (72, 24), "{flow:?}");
            assert!(done.deviation.triangle.iter().all(|d| *d <= big.on_rel), "{flow:?}");
            assert_eq!(done.deviation.worst_rel, big.worst_rel.max(small.worst_rel), "{flow:?}");
            for (g, d) in done.painted.groups.iter().zip(&done.deviation.groups) {
                let own = if big.groups.contains(&g.id) { big } else { small };
                assert!((d.max_rel * own.diagonal - d.max).abs() <= 1e-12 * own.diagonal, "{flow:?}: group {}", g.id);
                assert_eq!(d.verdict, measurements::Verdict::On, "{flow:?}: group {}", g.id);
            }
            let told = told.into_inner().unwrap();
            let top: Vec<&str> = told.iter().map(String::as_str).filter(|n| !n[1..].contains('.') || n[1..].starts_with("0.")).collect();
            let body = ["+1", "-1", "+2", "-2", "+3", "-3", "+4", "-4", "+5", "-5", "+6", "-6"];
            let want: Vec<&str> =
                ["+0", "-0", "+0.1"].into_iter().chain(body).chain(["-0.1", "+0.2"]).chain(body).chain(["-0.2", "+7", "-7"]).collect();
            assert_eq!(top, want, "{flow:?}");
            // the solid: each body built on its own, at its own tolerance, the two put together
            let (solid, whole) = super::solid(&done.mesh, &done.painted, &done.bodies, &Watch::none()).unwrap();
            assert_eq!((solid.bodies, solid.surface_faces(), solid.facet_faces(), whole), (2, 12, 0, None), "{flow:?}");
            assert_eq!((solid.vertices.len(), solid.edges.len(), solid.shells.len()), (16, 24, 2), "{flow:?}");
            assert_eq!(solid.tolerance, big.tol.max(1e-9 * big.diagonal), "{flow:?}");
            assert!((solid.mesh_volume - 1_000_001.0).abs() < 1e-6, "{flow:?}: {}", solid.mesh_volume);
            for (f, face) in solid.faces.iter().enumerate() {
                let body = usize::from(f >= 6);
                assert_eq!((face.body, face.shell), (body, body), "{flow:?}: face {f}");
                let ends = face.loops.iter().flatten().flat_map(|&(e, _)| [solid.edges[e].start, solid.edges[e].end]);
                assert!(ends.clone().count() == 8 && ends.into_iter().all(|v| (v >= 8) == (body == 1)), "{flow:?}: face {f}");
            }
            // each facet's face is its own body's, and holds it
            for (t, &f) in solid.facet_face.iter().enumerate() {
                assert_eq!(solid.faces[f].body, usize::from(t >= 12), "{flow:?}: facet {t}");
            }
            let one = super::super::brep::build(&done.mesh, &done.painted).unwrap();
            assert_eq!((one.bodies, one.faces.len(), one.edges.len(), one.vertices.len()), (2, 12, 24, 16), "{flow:?}");
        }
    }

    /// What a painting of bodies apart is, to tell two apart.
    fn told(u: &Untessellated) -> String {
        let groups: Vec<_> = u.painted.groups.iter().map(|g| (g.id, &g.tris, g.tol, g.kind().map(|k| k.name()), g.max_deviation)).collect();
        let regions: Vec<_> = u.regions.iter().map(|r| (&r.support, &r.cloud, r.tol)).collect();
        let measured: Vec<_> = u.deviation.groups.iter().map(|d| (d.max, d.rms, d.max_rel, d.verdict)).collect();
        let bodies: Vec<_> = u
            .bodies
            .iter()
            .map(|b| ((&b.regions, &b.groups, b.tol, b.on_rel, b.mesh.exact()), (b.worst_rel, b.rms_rel, b.share, b.area, b.surfaced, b.fills)))
            .collect();
        let d = &u.deviation;
        let whole = (u.mesh.exact(), u.painted.fills, u.painted.unpainted, u.settings.face_floor, d.share, d.worst_rel, d.rms_rel);
        format!("{:?}", (&u.painted.owner, groups, regions, (&d.levels, &d.triangle, measured), whole, bodies))
    }

    /// A painting of bodies apart holds together: the bodies' regions and groups one after the other, each facet in
    /// a group of its own body or none, each group numbered as it lies and its facets told so, as many measured as
    /// there are, and the whole's numbers the bodies' put together.
    fn sound(u: &Untessellated) {
        assert_eq!(u.deviation.groups.len(), u.painted.groups.len());
        let (mut r, mut g) = (0, 0);
        for b in &u.bodies {
            assert_eq!((b.regions.start, b.groups.start), (r, g));
            (r, g) = (b.regions.end, b.groups.end);
            assert!(b.facets.iter().all(|&t| usize::try_from(u.painted.owner[t]).map_or(true, |o| b.groups.contains(&o))));
            assert!(u.regions[b.regions.clone()].iter().all(|v| v.support.iter().chain(&v.cloud).all(|t| b.facets.contains(t))));
            assert!(u.painted.groups[b.groups.clone()].iter().all(|v| v.tris.iter().all(|t| b.facets.contains(t))));
            assert_eq!(b.tol, b.mesh.exact());
        }
        assert_eq!((r, g), (u.regions.len(), u.painted.groups.len()));
        for (i, g) in u.painted.groups.iter().enumerate() {
            assert!(g.id == i && g.tris.iter().all(|&t| u.painted.owner[t] == i as i64), "group {i}");
        }
        assert_eq!(u.painted.unpainted, u.painted.owner.iter().filter(|&&o| o < 0).count());
        assert_eq!(u.painted.fills, u.bodies.iter().map(|b| b.fills).sum::<usize>());
        assert!((u.deviation.share.iter().sum::<f64>() - 1.0).abs() < 1e-9, "{:?}", u.deviation.share);
        assert_eq!(u.deviation.worst_rel, u.bodies.iter().map(|b| b.worst_rel).fold(0.0, f64::max));
        assert!(u.mesh.exact() >= u.bodies.iter().map(|b| b.tol).fold(0.0, f64::max));
    }

    /// Three cubes, of sides 100, 1 and 10, painted body by body, then the middle one alone again: as it was
    /// painted, the same painting; at a tolerance given, that its own and the others' theirs; given a painting of two
    /// of its faces alone, made of its own mesh elsewhere, that in its place, the last body's groups moved up and
    /// numbered anew with their facets; painted once more, all as at first. A body the painting has not is refused.
    #[test]
    fn one_body_painted_anew_takes_its_place_and_the_others_keep_theirs() {
        let mut p = cube_at([0.0; 3], 100.0, false);
        p.extend(cube_at([200.0, 0.0, 0.0], 1.0, false));
        p.extend(cube_at([300.0, 0.0, 0.0], 10.0, false));
        let none = Watch::none();
        for &flow in FLOWS {
            let options = Options { bodies: true, flow, ..Options::default() };
            let first = untessellate(Mesh::new(p.clone()).unwrap(), &options, &none).unwrap();
            sound(&first);
            assert_eq!(first.bodies.iter().map(|b| b.groups.clone()).collect::<Vec<_>>(), [0..6, 6..12, 12..18], "{flow:?}");
            let was = told(&first);
            let again = repaint(first, 1, &options, &none).unwrap();
            sound(&again);
            assert_eq!(told(&again), was, "{flow:?}");

            let (tols, tol) = ([again.bodies[0].tol, again.bodies[2].tol], 3.0 * again.bodies[1].tol);
            let wider = repaint(again, 1, &Options { tol: Some(tol), ..options }, &none).unwrap();
            sound(&wider);
            assert_eq!([wider.bodies[0].tol, wider.bodies[2].tol], tols, "{flow:?}");
            assert!((wider.bodies[1].tol / tol - 1.0).abs() < 1e-9 && told(&wider) != was, "{flow:?}: {} for {tol}", wider.bodies[1].tol);
            let last: Vec<_> = wider.painted.groups[12..].iter().map(|g| g.tol).collect();
            assert!(last.iter().all(|t| t.is_some_and(|t| t <= 2.5 * tols[1] + 1e-12)), "{flow:?}: {last:?} of {}", tols[1]);

            let b = &wider.bodies[1];
            let regions: Vec<Region> = wider.regions[b.regions.clone()]
                .iter()
                .take(2)
                .map(|r| Region { surface: r.surface, support: b.own(&r.support, &none), tol: r.tol, kept: r.kept, cloud: b.own(&r.cloud, &none) })
                .collect();
            assert!(regions.iter().all(|r| r.support.len() == 2), "{flow:?}");
            let painted = painting::painted(&b.mesh, &regions, &none).unwrap();
            let deviation = measurements::measure(&b.mesh, &painted, &none);
            let (count, last): (usize, Vec<Vec<usize>>) = (painted.groups.len(), wider.painted.groups[12..].iter().map(|g| g.tris.clone()).collect());
            assert!(count < 6, "{flow:?}: {count} groups");
            let fewer = put(wider, 1, Piece { regions, painted, deviation }, &none).unwrap();
            sound(&fewer);
            let [big, small, mid] = &fewer.bodies[..] else { panic!("{flow:?}: {} bodies", fewer.bodies.len()) };
            assert_eq!((big.groups.clone(), small.groups.clone(), mid.groups.clone()), (0..6, 6..6 + count, 6 + count..12 + count), "{flow:?}");
            assert_eq!((big.regions.clone(), small.regions.clone(), mid.regions.clone()), (0..6, 6..8, 8..14), "{flow:?}");
            assert_eq!(fewer.painted.groups[mid.groups.clone()].iter().map(|g| g.tris.clone()).collect::<Vec<_>>(), last, "{flow:?}");
            // four of its six faces on no surface now: that much of the whole's area
            let bare = 4.0 / (6.0 * (100.0 * 100.0 + 1.0 + 10.0 * 10.0));
            assert!(
                (fewer.deviation.share[3] - bare).abs() < 1e-12 && (small.share[3] - 4.0 / 6.0).abs() < 1e-12,
                "{flow:?}: {:?}",
                fewer.deviation.share
            );
            assert!((small.tol / tol - 1.0).abs() < 1e-9, "{flow:?}: the body keeps its tolerance");

            let back = repaint(fewer, 1, &options, &none).unwrap();
            sound(&back);
            assert_eq!(told(&back), was, "{flow:?}");
            assert!(matches!(repaint(back, 3, &options, &none), Err(Error::Refused(why)) if why == "no body 4 to paint: the painting is of 3"));
        }
        let whole = untessellate(cube(), &Options { flow: FLOWS[0], ..Options::default() }, &none).unwrap();
        assert!(matches!(repaint(whole, 0, &Options { flow: FLOWS[0], ..Options::default() }, &none), Err(Error::Refused(_))));
    }

    /// A body's painting with a patch, put in its place, keeps the patch: a group on it, its facets the whole mesh's,
    /// measured against it; a painting of another body anew keeps it too; the body painted anew has none (the
    /// painters make no patch).
    #[test]
    fn a_body_painted_with_a_patch_keeps_it_in_the_whole() {
        let mut p = cube_at([0.0; 3], 100.0, false);
        p.extend(cube_at([200.0, 0.0, 0.0], 1.0, false));
        p.extend(cube_at([300.0, 0.0, 0.0], 10.0, false));
        let none = Watch::none();
        let options = Options { bodies: true, flow: FLOWS[0], ..Options::default() };
        let first = untessellate(Mesh::new(p).unwrap(), &options, &none).unwrap();
        let b = &first.bodies[1];
        let own: Vec<Region> = first.regions[b.regions.clone()]
            .iter()
            .map(|r| Region { support: b.own(&r.support, &none), cloud: b.own(&r.cloud, &none), ..r.clone() })
            .collect();
        // the first face a patch, the others their regions
        let face = own[0].support.clone();
        let fitted = super::super::patch::fit(&b.mesh, &face, b.mesh.exact(), &none).unwrap_or_else(|e| panic!("{}", e.why()));
        let given = painting::Patched { surface: fitted.surface.clone(), facets: face.clone(), tol: b.mesh.exact() };
        let regions = own[1..].to_vec();
        let painted = painting::painted_with(&b.mesh, &regions, std::slice::from_ref(&given), &none).unwrap();
        let deviation = measurements::measure(&b.mesh, &painted, &none);
        let global: Vec<usize> = face.iter().map(|&t| b.facets[t]).collect();
        let put_in = put(first, 1, Piece { regions, painted, deviation }, &none).unwrap();
        sound(&put_in);
        let on = |u: &Untessellated| -> Vec<(Vec<usize>, f64)> {
            u.painted
                .groups
                .iter()
                .filter(|g| g.patch.as_ref() == Some(&fitted.surface))
                .map(|g| {
                    let mut t = g.tris.clone();
                    t.sort_unstable();
                    (t, u.deviation.groups[g.id].max)
                })
                .collect()
        };
        let mut want = global.clone();
        want.sort_unstable();
        let laid = on(&put_in);
        assert_eq!(laid.len(), 1);
        assert_eq!(laid[0].0, want);
        assert!(laid[0].1 <= given.tol, "{} past {}", laid[0].1, given.tol);
        assert_eq!(painting::patch_count(&put_in.painted.groups), 1);
        let other = repaint(put_in, 0, &options, &none).unwrap();
        sound(&other);
        assert_eq!(on(&other), laid);
        let again = repaint(other, 1, &options, &none).unwrap();
        assert_eq!(painting::patch_count(&again.painted.groups), 0);
    }

    /// What is not a solid of several bodies is painted whole, asked or not: a cube, a cube with a cavity (two
    /// pieces, one body), and two cubes each with a facet missing (no solid).
    #[test]
    fn one_body_or_no_solid_is_painted_whole_whatever_is_asked() {
        let mut hollow = cube_at([0.0; 3], 3.0, false);
        hollow.extend(cube_at([1.0; 3], 1.0, true));
        let open = || [cube_at([0.0; 3], 1.0, false)[9..].to_vec(), cube_at([5.0, 0.0, 0.0], 1.0, false)[9..].to_vec()].concat();
        for (name, p) in [("a cube", cube_at([0.0; 3], 1.0, false)), ("a cavity", hollow), ("two open cubes", open())] {
            let paint = |bodies: bool| {
                untessellate(Mesh::new(p.clone()).unwrap(), &Options { bodies, flow: FLOWS[0], ..Options::default() }, &Watch::none()).unwrap()
            };
            let (asked, plain) = (paint(true), paint(false));
            assert!(asked.bodies.is_empty() && plain.bodies.is_empty(), "{name}");
            assert_eq!(asked.painted.owner, plain.painted.owner, "{name}");
            assert_eq!(asked.mesh.exact(), plain.mesh.exact(), "{name}");
            let tris = |u: &Untessellated| u.painted.groups.iter().map(|g| g.tris.clone()).collect::<Vec<_>>();
            assert_eq!(tris(&asked), tris(&plain), "{name}");
        }
        // a solid asked for too: the cavity's mesh is one (told with its bodies, not checked again), the open ones none
        let solid = Options { bodies: true, solid: true, flow: FLOWS[0], ..Options::default() };
        let mut hollow = cube_at([0.0; 3], 3.0, false);
        hollow.extend(cube_at([1.0; 3], 1.0, true));
        assert!(untessellate(Mesh::new(hollow).unwrap(), &solid, &Watch::none()).is_ok());
        let refused = untessellate(Mesh::new(open()).unwrap(), &solid, &Watch::none()).err();
        assert!(matches!(&refused, Some(Error::Refused(why)) if why.starts_with("no solid: ")), "{refused:?}");
    }

    /// A long plate on an edge of a small cube wound inside out: the mesh pairs the plate's facets with the cube's there, and
    /// each is painted as the part it is all the same, the cube by its own size and not the plate's.
    #[test]
    fn a_sheet_on_an_edge_of_a_body_is_painted_apart_from_it() {
        let mut p = cube_at([0.0; 3], 1.0, true);
        let [a, b, c, d] = [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 0.0, 101.0], [0.0, 0.0, 101.0]];
        p.extend([a, b, c, a, c, d].concat());
        let done = untessellate(Mesh::new(p).unwrap(), &Options { bodies: true, flow: FLOWS[0], ..Options::default() }, &Watch::none()).unwrap();
        assert_eq!(done.bodies.len(), 2);
        assert!(done.bodies[0].mesh.exact() < 0.1 * done.mesh.exact());
    }

    /// A small body whose facets alone are no solid by its own size's measure (a corner of one facet off the others'
    /// by less than the whole mesh pairs vertices within, more than the body's own mesh does): the solid is built of
    /// the whole mesh, as a mesh painted whole is, and the body's refusal is given with it.
    #[test]
    fn a_body_refused_alone_is_built_with_the_whole_mesh() {
        let big = cube_at([0.0; 3], 1000.0, false);
        // the whole mesh pairs vertices within about 2.4e-3, the small cube's own within 1.7e-6
        let cracked = [5e-4, -5e-4].into_iter().find_map(|d| {
            let mut p = big.clone();
            let mut small = cube_at([2000.0, 0.0, 0.0], 1.0, false);
            small[0] += d;
            p.extend(small);
            let told = super::super::brep::bodies(&Mesh::new(p.clone()).unwrap());
            (told.refused.is_none() && told.count == 2).then_some(p)
        });
        let p = cracked.expect("the corner moved either way is paired with the others in the whole mesh");
        let done = untessellate(Mesh::new(p).unwrap(), &Options { bodies: true, flow: FLOWS[0], ..Options::default() }, &Watch::none()).unwrap();
        assert_eq!(done.bodies.len(), 2);
        let (solid, whole) = super::solid(&done.mesh, &done.painted, &done.bodies, &Watch::none()).unwrap();
        assert!(whole.as_deref().is_some_and(|why| why.starts_with("body 2: ")), "{whole:?}");
        // the whole mesh's solid, at the whole mesh's tolerance (the facet apart in its body's mesh may be a face more)
        assert_eq!((solid.bodies, solid.tolerance), (2, done.mesh.exact().max(1e-9 * done.mesh.diagonal)));
        assert!(solid.faces.len() >= 12 && solid.facet_face.len() == 24, "{} faces", solid.faces.len());
    }

    /// A tolerance given holds for every body; a body too small to take it is painted at the most it can.
    #[test]
    fn a_tolerance_given_is_each_bodys_up_to_what_it_can_take() {
        let mut p = cube_at([0.0; 3], 100.0, false);
        p.extend(cube_at([200.0, 0.0, 0.0], 1.0, false));
        let options = Options { bodies: true, tol: Some(0.5), flow: FLOWS[0], ..Options::default() };
        let done = untessellate(Mesh::new(p).unwrap(), &options, &Watch::none()).unwrap();
        let [big, small] = &done.bodies[..] else { panic!("{} bodies", done.bodies.len()) };
        assert!((big.tol - 0.5).abs() < 1e-12, "{}", big.tol);
        assert!((small.tol - measurements::MAX_TOL * small.diagonal).abs() < 1e-12 && small.tol < 0.5, "{}", small.tol);
        assert!((done.mesh.exact() - 0.5).abs() < 1e-12, "{}", done.mesh.exact());
    }

    /// Stopped at any ask, painting body by body is cancelled.
    #[test]
    fn painting_body_by_body_stops_when_told() {
        let mut p = cube_at([0.0; 3], 100.0, false);
        p.extend(cube_at([200.0, 0.0, 0.0], 1.0, false));
        for &flow in FLOWS {
            let options = Options { bodies: true, flow, ..Options::default() };
            let asks = AtomicUsize::new(0);
            let count = || {
                asks.fetch_add(1, Ordering::Relaxed);
                false
            };
            untessellate(Mesh::new(p.clone()).unwrap(), &options, &Watch::new(&count, &|_| {})).unwrap();
            let n = asks.load(Ordering::Relaxed);
            assert!(n > 12, "{flow:?}: {n} asks");
            for k in 0..n {
                let seen = AtomicUsize::new(0);
                let stop = || seen.fetch_add(1, Ordering::Relaxed) >= k;
                let stopped = untessellate(Mesh::new(p.clone()).unwrap(), &options, &Watch::new(&stop, &|_| {}));
                // (a run asks when its thread's count passes a mark, so one may ask once less than another: then it
                // was never told to stop)
                let asked = seen.load(Ordering::Relaxed);
                assert!(
                    matches!(stopped, Err(Error::Cancelled)) || asked <= k,
                    "{flow:?}: stopped at ask {k} of {n}, {asked} asked: {:?}",
                    stopped.err()
                );
            }
        }
    }

    #[test]
    fn every_step_is_told_in_order_and_timed_by_the_callers_clock() {
        let steps = Mutex::new(Vec::new());
        let progress = |p: super::super::watch::Progress<'_>| {
            if let super::super::watch::Progress::Step(s) = p {
                steps.lock().unwrap().push((s.number.to_string(), s.seconds));
            }
        };
        // a clock that ticks one second each time it is read
        let ticks = AtomicUsize::new(0);
        let clock = || ticks.fetch_add(1, Ordering::Relaxed) as f64;
        let never = || false;
        let watch = Watch::new(&never, &progress).with_clock(&clock);
        let done = untessellate(cube(), &Options { flow: FLOWS[0], ..Options::default() }, &watch).unwrap();
        assert_eq!(done.painted.groups.len(), 6);
        let steps = steps.into_inner().unwrap();
        let top: Vec<&str> = steps.iter().map(|(n, _)| n.as_str()).filter(|n| !n.contains('.')).collect();
        assert_eq!(top, ["1", "2", "3", "4", "5", "6"]);
        // the painter's stages inside step 4, numbered on
        assert!(steps.iter().any(|(n, _)| n.starts_with("4.")));
        assert!(steps.iter().all(|(_, s)| s.is_some_and(|s| s >= 1.0)));
    }

    #[test]
    fn the_ng_flow_paints_by_the_same_steps_with_no_game_and_no_planes_first() {
        let said = Mutex::new(Vec::new());
        let progress = |p: super::super::watch::Progress<'_>| {
            if let super::super::watch::Progress::Step(s) = p {
                said.lock().unwrap().push((s.number.to_string(), s.said.to_string()));
            }
        };
        let never = || false;
        let watch = Watch::new(&never, &progress);
        let done = untessellate(cube(), &Options { flow: Flow::Ng, ..Options::default() }, &watch).unwrap();
        assert_eq!(type_counts(&done.painted.groups), [6, 0, 0, 0, 0, 0]);
        assert_eq!(done.painted.unpainted, 0);
        let said = said.into_inner().unwrap();
        let top: Vec<&str> = said.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(top, ["1", "2", "3", "4.1", "4.2", "4.3", "4.4", "4", "5", "6"]);
        assert!(said[1].1.starts_with("not played (the NG flow)"), "{}", said[1].1);
    }

    #[test]
    fn each_step_is_told_as_it_begins_then_as_it_ends() {
        use super::super::watch::Progress;
        let told = Mutex::new(Vec::new());
        let progress = |p: Progress<'_>| match p {
            Progress::Begun { number, .. } => told.lock().unwrap().push(format!("+{number}")),
            Progress::Step(s) => told.lock().unwrap().push(format!("-{}", s.number)),
            _ => {}
        };
        let never = || false;
        let watch = Watch::new(&never, &progress);
        untessellate(cube(), &Options { flow: FLOWS[0], ..Options::default() }, &watch).unwrap();
        let told = told.into_inner().unwrap();
        // each step begins once, before it ends, and ends once; the flow's first step begins first and its last ends last
        for (i, t) in told.iter().enumerate().filter(|(_, t)| t.starts_with('-')) {
            let begun = format!("+{}", &t[1..]);
            assert_eq!(told[..i].iter().filter(|b| **b == begun).count(), 1, "{t} begun once before it ends");
            assert_eq!(told.iter().filter(|e| *e == t).count(), 1, "{t} ends once");
        }
        assert_eq!(told.iter().filter(|t| t.starts_with('+')).count(), told.iter().filter(|t| t.starts_with('-')).count());
        assert_eq!((told.first().map(String::as_str), told.last().map(String::as_str)), (Some("+1"), Some("-6")));
    }

    #[test]
    fn without_a_clock_no_step_is_timed() {
        let seconds = Mutex::new(Vec::new());
        let progress = |p: super::super::watch::Progress<'_>| {
            if let super::super::watch::Progress::Step(s) = p {
                seconds.lock().unwrap().push(s.seconds);
            }
        };
        let never = || false;
        let watch = Watch::new(&never, &progress);
        untessellate(cube(), &Options { flow: FLOWS[0], ..Options::default() }, &watch).unwrap();
        let seconds = seconds.into_inner().unwrap();
        assert!(!seconds.is_empty() && seconds.iter().all(Option::is_none));
    }
}
