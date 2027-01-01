//! The memory ledger (watch.rs): the same on any pool; under any quota below its peak the painting stops with
//! OverQuota, and at its peak it paints as with no quota; and it follows the memory the painting really holds (a
//! counting allocator: this test binary's own).

mod common;

use common::testdata;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use untessellator::measurements::FaceTol;
use untessellator::watch::{Error, Watch, default_quota};
use untessellator::{borders, brep, merged, mesh, mesh::Mesh, painting, painting::Painted, pipeline, stl, waves};

/// The heap now and at its peak (since last reset), as allocated through this binary.
struct Counting;
static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn grew(by: usize) {
    let now = NOW.fetch_add(by, Relaxed) + by;
    PEAK.fetch_max(now, Relaxed);
}

// SAFETY: every call goes to System with the same arguments; the counters only count.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        grew(l.size());
        // SAFETY: as System::alloc
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        // SAFETY: as System::dealloc
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        if size > l.size() {
            grew(size - l.size());
        } else {
            NOW.fetch_sub(l.size() - size, Relaxed);
        }
        // SAFETY: as System::realloc
        unsafe { System.realloc(p, l, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// Held by each test: the counters are this binary's, so its tests run one at a time.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn alone() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

const PARTS: [&str; 3] = ["SampleBracket", "ball-seat", "countersunk-plate"];

fn mesh(name: &str) -> Mesh {
    Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()).unwrap()
}

/// The painting under `watch`, its regions read by the NG loop (`ng`) or the classic flow.
fn paint(ng: bool, mesh: &Mesh, watch: &Watch) -> Result<Painted, Error> {
    let regions =
        if ng { painting::surfaces_ng(mesh, FaceTol::Chord, painting::ExplorerNg::default(), watch)? } else { painting::surfaces(mesh, watch)? };
    painting::painted(mesh, &regions, watch)
}

#[test]
fn below_its_peak_it_stops_over_the_quota() {
    let _alone = alone();
    for (name, ng) in PARTS.into_iter().flat_map(|n| [(n, false), (n, true)]) {
        let m = mesh(name);
        let free = Watch::none();
        let plain = paint(ng, &m, &free).unwrap();
        let peak = free.peak();
        assert!(peak > 0 && peak < default_quota(m.count), "{name}: peak {peak} of {}", default_quota(m.count));
        // at its peak: as with no quota
        let at = Watch::none().with_quota(peak);
        let same = paint(ng, &mesh(name), &at).unwrap();
        assert_eq!(same.owner, plain.owner, "{name}");
        // below it, anywhere from a few bytes to most of it: OverQuota, holding more than the quota
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (peak as f64 * share) as usize;
            match paint(ng, &mesh(name), &Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => {
                    assert!(used > q && q == quota, "{name}: {used} held, quota {q}");
                }
                other => panic!("{name}: quota {quota} of a peak {peak}: {:?}", other.map(|p| p.groups.len())),
            }
        }
    }
}

#[test]
fn the_ledger_follows_the_heap() {
    // the heap counted is this test's alone: the others wait (alone)
    let _alone = alone();
    for (name, ng) in [("ball-seat", false), ("countersunk-plate", false), ("ball-seat", true), ("countersunk-plate", true)] {
        let start = NOW.load(Relaxed);
        let m = mesh(name);
        // the peak from here: the mesh as built, not what building it took (that is the caller's, before the watch)
        PEAK.store(NOW.load(Relaxed), Relaxed);
        let watch = Watch::none();
        paint(ng, &m, &watch).unwrap();
        // the heap at the painting's peak, the mesh it was given included
        let real = PEAK.load(Relaxed) - start;
        let ledger = watch.peak();
        let ratio = real as f64 / ledger as f64;
        println!("{name} (ng {ng}): heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "{name} (ng {ng}): the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
    }
}

/// One region of thousands of facets, a ring's: what its walk holds is counted once: counted again as it grows, the
/// ledger came to twice the heap.
#[test]
fn a_large_regions_walk_is_counted_as_it_is() {
    const AROUND: usize = 128;
    const ACROSS: usize = 48;
    let _alone = alone();
    let at = |k: usize, j: usize| {
        let [a, b] = [(k % AROUND, AROUND), (j % ACROSS, ACROSS)].map(|(i, n)| std::f64::consts::TAU * i as f64 / n as f64);
        let r = 20.0 + 5.0 * b.cos();
        [r * a.cos(), r * a.sin(), 5.0 * b.sin()]
    };
    let soup: Vec<f64> = (0..AROUND * ACROSS)
        .flat_map(|i| {
            let (k, j) = (i / ACROSS, i % ACROSS);
            let [a, b, c, d] = [at(k, j), at(k + 1, j), at(k + 1, j + 1), at(k, j + 1)];
            [a, b, c, a, c, d].concat()
        })
        .collect();
    let start = NOW.load(Relaxed);
    let m = Mesh::new(soup).unwrap();
    PEAK.store(NOW.load(Relaxed), Relaxed);
    let watch = Watch::none();
    assert_eq!(paint(true, &m, &watch).unwrap().groups.len(), 1);
    let (real, ledger) = (PEAK.load(Relaxed) - start, watch.peak());
    let ratio = real as f64 / ledger as f64;
    println!("a ring: heap {real} bytes, ledger {ledger}: {ratio:.2}");
    assert!((0.7..=1.5).contains(&ratio), "the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
}

/// Two test parts side by side, a solid of two bodies, painted body by body (pipeline::untessellate with
/// Options::bodies), by each flow: the ledger follows the heap (the whole mesh held while each body's own is
/// painted), at its peak it paints as with no quota, and below it it stops over the quota.
#[test]
fn the_bodies_painted_apart_are_counted() {
    let _alone = alone();
    let two = || {
        let mut p = stl::load(&testdata().join("ball-seat.stl")).unwrap();
        let beside = stl::load(&testdata().join("countersunk-plate.stl")).unwrap();
        p.extend(beside.chunks(3).flat_map(|c| [c[0] + 1000.0, c[1], c[2]]));
        p
    };
    for flow in [pipeline::Flow::Classic, pipeline::Flow::Ng] {
        let options = pipeline::Options { bodies: true, flow, ..Default::default() };
        let start = NOW.load(Relaxed);
        let m = Mesh::new(two()).unwrap();
        PEAK.store(NOW.load(Relaxed), Relaxed);
        let watch = Watch::none();
        let plain = pipeline::untessellate(m, &options, &watch).unwrap();
        assert_eq!(plain.bodies.len(), 2, "{flow:?}");
        let real = PEAK.load(Relaxed) - start;
        let ledger = watch.peak();
        let watch_peak_of_painting = ledger;
        let ratio = real as f64 / ledger as f64;
        println!("two bodies ({flow:?}): heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "{flow:?}: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
        let at = pipeline::untessellate(Mesh::new(two()).unwrap(), &options, &Watch::none().with_quota(ledger)).unwrap();
        assert_eq!(at.painted.owner, plain.painted.owner, "{flow:?}");
        // the solid of the bodies, each built on its own (pipeline::solid): its ledger follows the heap too
        let build = |w: &Watch| pipeline::solid(&plain.mesh, &plain.painted, &plain.bodies, w).map(|(b, whole)| (b.bodies, b.faces.len(), whole));
        let start = NOW.load(Relaxed);
        PEAK.store(start, Relaxed);
        let watch = Watch::none();
        let built = build(&watch).unwrap();
        assert_eq!((built.0, &built.2), (2, &None), "{flow:?}");
        let (real, ledger) = (PEAK.load(Relaxed) - start, watch.peak());
        let ratio = real as f64 / ledger as f64;
        println!("two bodies' solid ({flow:?}): heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "{flow:?}: the solid's heap peak {real} is {ratio:.2} x the ledger's {ledger}");
        assert_eq!(build(&Watch::none().with_quota(ledger)).unwrap(), built, "{flow:?}");
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (ledger as f64 * share) as usize;
            match build(&Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{flow:?}: the solid: {used} held, quota {q}"),
                other => panic!("{flow:?}: the solid: quota {quota} of a peak {ledger}: {other:?}"),
            }
        }
        let ledger = watch_peak_of_painting;
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (ledger as f64 * share) as usize;
            match pipeline::untessellate(Mesh::new(two()).unwrap(), &options, &Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{flow:?}: {used} held, quota {q}"),
                other => panic!("{flow:?}: quota {quota} of a peak {ledger}: {:?}", other.map(|u| u.painted.groups.len())),
            }
        }
        // one body painted anew (pipeline::repaint), the painting it is of held meanwhile: the ledger follows the heap,
        // the painting's own heap counted with what the body's takes
        let owner = plain.painted.owner.clone();
        drop(plain);
        let painted = || pipeline::untessellate(Mesh::new(two()).unwrap(), &options, &Watch::none()).unwrap();
        let start = NOW.load(Relaxed);
        let before = painted();
        PEAK.store(NOW.load(Relaxed), Relaxed);
        let watch = Watch::none();
        let again = pipeline::repaint(before, 0, &options, &watch).unwrap();
        let (real, ledger) = (PEAK.load(Relaxed) - start, watch.peak());
        let ratio = real as f64 / ledger as f64;
        println!("a body of two painted anew ({flow:?}): heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "{flow:?}: a body anew: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
        assert_eq!(again.painted.owner, owner, "{flow:?}");
        let at = pipeline::repaint(painted(), 0, &options, &Watch::none().with_quota(ledger)).unwrap();
        assert_eq!(at.painted.owner, owner, "{flow:?}");
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (ledger as f64 * share) as usize;
            match pipeline::repaint(painted(), 0, &options, &Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{flow:?}: a body anew: {used} held, quota {q}"),
                other => panic!("{flow:?}: a body anew: quota {quota} of a peak {ledger}: {:?}", other.map(|u| u.painted.groups.len())),
            }
        }
        // and a body given a painting made elsewhere (pipeline::put): the painting and the piece are what is held
        let piece = |u: &pipeline::Untessellated| {
            let (b, none) = (&u.bodies[1], Watch::none());
            let regions: Vec<painting::Region> = u.regions[b.regions.clone()]
                .iter()
                .map(|r| painting::Region {
                    surface: r.surface,
                    support: b.own(&r.support, &none),
                    tol: r.tol,
                    kept: r.kept,
                    cloud: b.own(&r.cloud, &none),
                })
                .collect();
            let painted = painting::painted(&b.mesh, &regions, &none).unwrap();
            let deviation = untessellator::measurements::measure(&b.mesh, &painted, &none);
            pipeline::Piece { regions, painted, deviation }
        };
        let (watch, u) = (Watch::none(), painted());
        let given = piece(&u);
        let put = pipeline::put(u, 1, given, &watch).unwrap();
        assert_eq!(put.painted.owner, owner, "{flow:?}");
        assert!(watch.peak() >= put.mesh.bytes() + put.bodies.iter().map(|b| b.mesh.bytes()).sum::<usize>(), "{flow:?}: {}", watch.peak());
        let u = painted();
        let given = piece(&u);
        assert!(matches!(pipeline::put(u, 1, given, &Watch::none().with_quota(watch.peak() / 2)), Err(Error::OverQuota { .. })), "{flow:?}");
        // and the bodies told, nothing painted yet (pipeline::unpainted): their tolerances the painting's, bodies that are
        // not the facets each once refused
        let told = |u: &pipeline::Untessellated| -> Vec<pipeline::Told> {
            u.bodies.iter().map(|b| pipeline::Told { facets: b.facets.clone(), on_rel: b.on_rel, settings: b.settings }).collect()
        };
        let (watch, u) = (Watch::none(), painted());
        let bare = pipeline::unpainted(painted().mesh, u.settings, told(&u), &watch).unwrap();
        assert!(bare.painted.unpainted == bare.mesh.count && bare.bodies.iter().zip(&u.bodies).all(|(a, b)| a.tol == b.tol), "{flow:?}");
        assert!(watch.peak() >= bare.mesh.bytes() + bare.bodies.iter().map(|b| b.mesh.bytes()).sum::<usize>(), "{flow:?}: {}", watch.peak());
        let little = Watch::none().with_quota(watch.peak() / 2);
        assert!(matches!(pipeline::unpainted(painted().mesh, u.settings, told(&u), &little), Err(Error::OverQuota { .. })), "{flow:?}");
        for wrong in [
            (|b| drop(b.pop())) as fn(&mut Vec<pipeline::Told>),
            |b| b[0].facets.push(usize::MAX),
            |b| b[1].facets[0] = 0,
            |b| b[0].on_rel = f64::NAN,
        ] {
            let mut bodies = told(&u);
            wrong(&mut bodies);
            assert!(matches!(pipeline::unpainted(painted().mesh, u.settings, bodies, &Watch::none()), Err(Error::Refused(_))), "{flow:?}");
        }
    }
}

/// The barriers a caller gives the NG loop (painting::Barriers): counted while they are made, a quota below them
/// stopping that, and held by the loop with the mesh they are of.
#[test]
fn the_barriers_are_counted() {
    let _alone = alone();
    let m = mesh("SampleBracket");
    let pairs: Vec<(usize, usize)> = (0..m.count).step_by(7).filter_map(|g| m.adjacency[g].first().map(|e| (g, e.neighbor))).collect();
    let making = Watch::none();
    let some = painting::Barriers::new(&m, &pairs, &making).unwrap();
    assert!(
        some.edges() > 0 && some.bytes() >= m.count && making.peak() >= m.count,
        "{} edges, {} bytes, peak {}",
        some.edges(),
        some.bytes(),
        making.peak()
    );
    let over = painting::Barriers::new(&m, &pairs, &Watch::none().with_quota(m.count / 2));
    assert!(matches!(over, Err(Error::OverQuota { .. })), "{:?}", over.map(|b| b.edges()));
    // barriers that shut no edge change no walk: the loop's ledger is the plain one's and their bytes
    let none = painting::Barriers::new(&m, &[], &Watch::none()).unwrap();
    let (plain, given) = (Watch::none(), Watch::none());
    let a = painting::surfaces_ng(&m, FaceTol::Chord, painting::ExplorerNg::default(), &plain).unwrap();
    let b = painting::surfaces_ng(&m, FaceTol::Chord, painting::ExplorerNg { barriers: Some(&none), ..Default::default() }, &given).unwrap();
    assert_eq!(a.len(), b.len());
    assert_eq!(given.peak(), plain.peak() + none.bytes());
}

/// The border finder (borders::find, experimental): its ledger follows the heap, and below its peak it stops over the quota.
#[test]
fn the_border_finder_is_counted() {
    let _alone = alone();
    for name in PARTS {
        let start = NOW.load(Relaxed);
        let m = mesh(name);
        PEAK.store(NOW.load(Relaxed), Relaxed);
        let watch = Watch::none();
        let found = borders::find(&m, &watch).unwrap();
        let real = PEAK.load(Relaxed) - start;
        let ledger = watch.peak();
        let ratio = real as f64 / ledger as f64;
        println!("{name} borders: heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "{name} borders: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
        let same = borders::find(&m, &Watch::none().with_quota(ledger)).unwrap();
        assert_eq!(same.chains.len(), found.chains.len(), "{name}");
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (ledger as f64 * share) as usize;
            match borders::find(&m, &Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{name}: {used} held, quota {q}"),
                other => panic!("{name} borders: quota {quota} of a peak {ledger}: {:?}", other.map(|b| b.chains.len())),
            }
        }
    }
}

/// The borders located against the surfaces (brep::conflicts_located), the defects of a mesh that is no solid
/// located (brep::defects_located, the part with a facet left out), the faults of its solid (Brep::faults), the
/// solid built (brep::build_watched) and the mesh's bodies told (brep::bodies_watched: the part's, and its pieces
/// with a facet left out; and many that share an edge, told apart or not): each one's ledger follows the heap, and below its peak it stops over the quota.
#[test]
fn the_located_faults_are_counted() {
    let _alone = alone();
    // many shells within one, told inside it over a tree of its facets
    let boxes = common::gridded::boxes_in_a_box(40);
    let [wedges, lenses] = [common::shared_edge::wedges, common::shared_edge::lenses].map(|many| Mesh::new(many(5000)).unwrap());
    for name in PARTS {
        let m = mesh(name);
        let painted = paint(false, &m, &Watch::none()).unwrap();
        let open = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()[9..].to_vec()).unwrap();
        let solid = brep::build(&m, &painted).unwrap();
        let runs: [(&str, &dyn Fn(&Watch) -> Result<usize, Error>); 10] = [
            ("conflicts located", &|w| brep::conflicts_located(&m, &painted, FaceTol::Chord, w).map(|(c, l)| c.border + l.vertices.len())),
            ("defects located", &|w| brep::defects_located(&open, w).map(|d| d.open.len())),
            ("solid's faults", &|w| solid.faults(w).map(|f| f.len())),
            ("solid off its mesh", &|w| solid.off_mesh(&m, w).map(|o| o.len())),
            ("solid built", &|w| brep::build_watched(&m, &painted, w).map(|b| b.faces.len())),
            ("bodies told", &|w| brep::bodies_watched(&m, w).map(|b| b.count)),
            ("pieces told", &|w| brep::bodies_watched(&open, w).map(|b| b.count)),
            ("boxes in a box told", &|w| brep::bodies_watched(&boxes, w).map(|b| b.count)),
            ("wedges round an edge told", &|w| brep::bodies_watched(&wedges, w).map(|b| b.count)),
            ("bodies in each other told", &|w| brep::bodies_watched(&lenses, w).map(|b| b.count)),
        ];
        for (what, run) in runs {
            let start = NOW.load(Relaxed);
            PEAK.store(start, Relaxed);
            let watch = Watch::none();
            let found = run(&watch).unwrap();
            let real = PEAK.load(Relaxed) - start;
            let ledger = watch.peak();
            let ratio = real as f64 / ledger as f64;
            println!("{name} {what}: heap {real} bytes, ledger {ledger}: {ratio:.2}");
            assert!((0.5..=2.0).contains(&ratio), "{name} {what}: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
            assert_eq!(run(&Watch::none().with_quota(ledger)).unwrap(), found, "{name} {what}");
            for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
                let quota = (ledger as f64 * share) as usize;
                match run(&Watch::none().with_quota(quota)) {
                    Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{name} {what}: {used} held, quota {q}"),
                    other => panic!("{name} {what}: quota {quota} of a peak {ledger}: {other:?}"),
                }
            }
        }
    }
}

/// The checks of a solid (solid::check), of curved faces, many flat ones, two bodies through each other and a freeform
/// one, and the verdict on a solid in memory (solid::judge): the ledger follows the heap, at its peak they find what they find with no quota, and below it they stop over
/// the quota.
#[test]
fn the_solids_checks_are_counted() {
    let _alone = alone();
    for (name, m) in common::models::all() {
        solid_is_counted(&format!("{name} checked"), &|w| untessellator::solid::check(&m, None, w).map(|c| format!("{c:?}")));
    }
    // a solid in memory judged: its seams, its model, its gaps and its checks
    for (name, b) in common::models::solids() {
        solid_is_counted(&format!("{name} judged"), &|w| untessellator::solid::judge::judge(&b, w).map(|j| j.line));
    }
}

/// What `run` finds of a solid: its ledger as the_solids_checks_are_counted says.
fn solid_is_counted(what: &str, run: &dyn Fn(&Watch) -> Result<String, Error>) {
    let start = NOW.load(Relaxed);
    PEAK.store(start, Relaxed);
    let watch = Watch::none();
    let found = run(&watch).unwrap();
    let (real, ledger) = (PEAK.load(Relaxed) - start, watch.peak());
    let ratio = real as f64 / ledger as f64;
    println!("{what}: heap {real} bytes, ledger {ledger}: {ratio:.2}");
    assert!((0.5..=2.0).contains(&ratio), "{what}: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
    assert_eq!(run(&Watch::none().with_quota(ledger)).unwrap(), found, "{what}");
    for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
        let quota = (ledger as f64 * share) as usize;
        match run(&Watch::none().with_quota(quota)) {
            Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{what}: {used} held, quota {q}"),
            other => panic!("{what}: quota {quota} of a peak {ledger}: {other:?}"),
        }
    }
}

/// A solid whose top is unpainted facets with many vertices closer than its tolerance (a box crossed by narrow strips
/// of cells, its other sides faces on their planes), merged as it is built (brep::build_watched): its ledger follows the heap, at its peak it gives what it gives
/// with no quota, and below it it stops over the quota.
#[test]
fn a_solid_merging_its_facet_vertices_is_counted() {
    let _alone = alone();
    let m = common::gridded::strips(16, 3, 0.5);
    let painted = common::gridded::all_but_the_top(&m);
    let run = |w: &Watch| brep::build_watched(&m, &painted, w).map(|b| (b.facet_faces(), b.vertices.len()));
    let start = NOW.load(Relaxed);
    PEAK.store(start, Relaxed);
    let watch = Watch::none();
    let found = run(&watch).unwrap();
    assert!(found.0 < painted.unpainted, "nothing merged");
    let real = PEAK.load(Relaxed) - start;
    let ledger = watch.peak();
    let ratio = real as f64 / ledger as f64;
    println!("solid merging: heap {real} bytes, ledger {ledger}: {ratio:.2}");
    assert!((0.5..=2.0).contains(&ratio), "solid merging: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
    assert_eq!(run(&Watch::none().with_quota(ledger)).unwrap(), found);
    for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
        let quota = (ledger as f64 * share) as usize;
        match run(&Watch::none().with_quota(quota)) {
            Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "solid merging: {used} held, quota {q}"),
            other => panic!("solid merging: quota {quota} of a peak {ledger}: {other:?}"),
        }
    }
}

/// A solid checked as it is built (brep::build_checked, a judge blaming one face on a surface each round), the
/// solid of a round kept beside the next: its ledger follows the heap, at its peak it gives what it gives with no
/// quota, and below it it stops over the quota.
#[test]
fn a_checked_solid_is_counted() {
    let _alone = alone();
    let m = common::gridded::strips(16, 3, 0.5);
    let painted = common::gridded::all_but_the_top(&m);
    let judge = |b: &brep::Brep| brep::Judged {
        valid: !(0..b.faces.len()).any(|f| b.faces[f].on_surface()),
        blames: (0..b.faces.len())
            .filter(|&f| b.faces[f].on_surface())
            .take(1)
            .map(|f| brep::Blame { kind: "loop-direction".into(), place: [0.0; 3], at: vec![f], near: Vec::new() })
            .collect(),
        line: String::new(),
    };
    let check = brep::Check::by(&judge, 0.5, "8");
    checked_is_counted("solid checked", &m, &painted, &check);
    // a loft whose faces leave the mesh, given up for that
    let (m, painted) = common::gridded::painted_loft(32, 10, 0.2, 1e-3);
    let judge = |_: &brep::Brep| brep::Judged { valid: true, ..Default::default() };
    checked_is_counted("solid brought onto its mesh", &m, &painted, &brep::Check::by(&judge, 0.5, "8"));
}

/// Work the rest can do without (Watch::if_it_fits) has the memory the quota leaves: where it needs more it is given up
/// and the watch goes on, its peak never past the quota; cancelled, both stop.
#[test]
fn work_that_does_not_fit_is_done_without() {
    let watch = Watch::none().with_quota(1000);
    let mut held = watch.charge("the rest");
    assert!(!held.set(600));
    let needs = |bytes: usize| {
        watch.if_it_fits(|w| {
            assert_eq!(w.quota(), Some(400));
            w.charge("more").set(bytes);
            w.check().map(|()| bytes)
        })
    };
    assert_eq!((needs(300), watch.peak()), (Ok(Some(300)), 900));
    assert_eq!((needs(401), watch.peak()), (Ok(None), 1000));
    assert_eq!((watch.stopped(), watch.check(), needs(400)), (false, Ok(()), Ok(Some(400))));
    // what it is refused for is told, and does not stop the rest either
    assert_eq!(watch.if_it_fits(|_| Err::<(), _>(Error::Refused("no".into()))), Err(Error::Refused("no".into())));
    assert_eq!(watch.check(), Ok(()));
    // cancelled within it, the rest is
    let asked = std::sync::atomic::AtomicUsize::new(0);
    let second = || asked.fetch_add(1, Relaxed) == 1;
    let watch = Watch::new(&second, &|_| {});
    assert_eq!(watch.if_it_fits(|w| w.check()), Err(Error::Cancelled));
    assert!(watch.stopped());
}

/// The solid of `painted` built with `check`, in more rounds than two: its ledger as a_checked_solid_is_counted says.
fn checked_is_counted(what: &str, m: &Mesh, painted: &Painted, check: &brep::Check) {
    let run = |w: &Watch| brep::build_checked(m, painted, check, w).map(|(b, c)| (b.facet_faces(), b.vertices.len(), c.rounds));
    let start = NOW.load(Relaxed);
    PEAK.store(start, Relaxed);
    let watch = Watch::none();
    let found = run(&watch).unwrap();
    assert!(found.2 > 2, "{found:?}");
    let real = PEAK.load(Relaxed) - start;
    let ledger = watch.peak();
    let ratio = real as f64 / ledger as f64;
    println!("{what}: heap {real} bytes, ledger {ledger}: {ratio:.2}");
    assert!((0.5..=2.0).contains(&ratio), "{what}: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
    assert_eq!(run(&Watch::none().with_quota(ledger)).unwrap(), found);
    for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
        let quota = (ledger as f64 * share) as usize;
        match run(&Watch::none().with_quota(quota)) {
            Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{what}: {used} held, quota {q}"),
            other => panic!("{what}: quota {quota} of a peak {ledger}: {other:?}"),
        }
    }
}

/// The regions read by merging (merged::regions, experimental): the ledger follows the heap, and below its peak they stop
/// over the quota.
#[test]
fn the_merged_regions_are_counted() {
    let _alone = alone();
    for name in PARTS {
        let start = NOW.load(Relaxed);
        let m = mesh(name);
        PEAK.store(NOW.load(Relaxed), Relaxed);
        let watch = Watch::none();
        let found = merged::regions(&m, &watch).unwrap();
        let real = PEAK.load(Relaxed) - start;
        let ledger = watch.peak();
        let ratio = real as f64 / ledger as f64;
        println!("{name} merged regions: heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "{name} merged regions: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
        let same = merged::regions(&m, &Watch::none().with_quota(ledger)).unwrap();
        assert_eq!(same.region, found.region, "{name}");
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (ledger as f64 * share) as usize;
            match merged::regions(&m, &Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{name}: {used} held, quota {q}"),
                other => panic!("{name} merged regions: quota {quota} of a peak {ledger}: {:?}", other.map(|r| r.count)),
            }
        }
    }
}

/// The facets of a file told apart, those it repeats left out (mesh::once): the ledger follows the heap, and below its
/// peak it stops over the quota.
#[test]
fn the_facets_told_apart_are_counted() {
    let _alone = alone();
    let plain = untessellator_shapes::saddle(60).0;
    for (name, positions) in [("each once", plain.clone()), ("each twice", [plain.clone(), plain].concat())] {
        let count = positions.len() / 9;
        let given = positions.clone();
        let start = NOW.load(Relaxed);
        PEAK.store(start, Relaxed);
        let watch = Watch::none();
        let once = mesh::once(given, &watch).unwrap();
        assert_eq!(once.positions.len() / 9 + once.repeated, count);
        let (real, ledger) = (PEAK.load(Relaxed) - start, watch.peak());
        let ratio = real as f64 / ledger as f64;
        println!("facets {name}: heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "facets {name}: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
        assert!(mesh::once(positions.clone(), &Watch::none().with_quota(ledger)).is_ok());
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (ledger as f64 * share) as usize;
            match mesh::once(positions.clone(), &Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{name}: {used} held, quota {q}"),
                other => panic!("facets {name}: quota {quota} of a peak {ledger}: {:?}", other.map(|o| o.repeated)),
            }
        }
    }
}

/// The borders read by fronts (waves::find, experimental): the ledger follows the heap, and below its peak they stop
/// over the quota.
#[test]
fn the_fronts_are_counted() {
    let _alone = alone();
    for name in PARTS {
        let start = NOW.load(Relaxed);
        let m = mesh(name);
        PEAK.store(NOW.load(Relaxed), Relaxed);
        let watch = Watch::none();
        let found = waves::find(&m, &watch).unwrap();
        let real = PEAK.load(Relaxed) - start;
        let ledger = watch.peak();
        let ratio = real as f64 / ledger as f64;
        println!("{name} fronts: heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "{name} fronts: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
        let same = waves::find(&m, &Watch::none().with_quota(ledger)).unwrap();
        assert_eq!(same, found, "{name}");
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (ledger as f64 * share) as usize;
            match waves::find(&m, &Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{name}: {used} held, quota {q}"),
                other => panic!("{name} fronts: quota {quota} of a peak {ledger}: {:?}", other.map(|r| r.fronts)),
            }
        }
    }
}

/// A saddle of `n` x `n` cells, two facets each: a freeform face as a patch's input.
fn saddle(n: usize) -> Mesh {
    Mesh::new(untessellator_shapes::saddle(n).0).unwrap()
}

/// A patch's space (patch::space), its fit (patch::fit), its fit with two guides (patch::fit_guided) and its fit laid by
/// three walls and a guide across (patch::fit_drawn), the guides it finds itself (patch::guides_found), its nearest fit
/// (patch::fit_guided_near) and its facets unpinched (patch::unpinched), on a saddle of 7200 facets: each one's ledger follows the heap (the mesh, made before, aside), at its peak it gives what it gives
/// with no quota, and below it it stops over the quota.
#[test]
fn a_patch_is_counted() {
    use untessellator::patch;
    let _alone = alone();
    let m = saddle(60);
    let all: Vec<usize> = (0..m.count).collect();
    type Run<'a> = Box<dyn Fn(&Watch) -> Result<usize, Error> + 'a>;
    let fitted = |w: &Watch| match patch::fit(&m, &all, m.exact(), w) {
        Ok(p) => Ok(p.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => panic!("refused: {}", e.why()),
    };
    let made = patch::fit(&m, &all, m.exact(), &Watch::none()).unwrap_or_else(|e| panic!("{}", e.why())).surface;
    let again = |w: &Watch| match patch::between(&m, &all, &made, w) {
        Ok(d) => Ok(usize::from(d.is_some())),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => panic!("refused: {}", e.why()),
    };
    // the same with an L of its facets left out: a hole its middle does not see all of, closed between its own vertices
    let holed: Vec<usize> = (0..m.count)
        .filter(|&t| {
            let (a, b) = (m.centroids[t][0], m.centroids[t][1]);
            !((-3.0..3.0).contains(&a) && (-3.0..-2.0).contains(&b) || (-3.0..-2.0).contains(&a) && (-3.0..3.0).contains(&b))
        })
        .collect();
    let round_hole = |w: &Watch| match patch::fit(&m, &holed, m.exact(), w) {
        Ok(p) => Ok(p.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => panic!("refused: {}", e.why()),
    };
    // with a U guide and a V guide crossing it, from border to border (the saddle's grid vertices along two lines)
    let at = |i: usize, j: usize| {
        let (a, b) = (-5.0 + 10.0 * i as f64 / 60.0, -5.0 + 10.0 * j as f64 / 60.0);
        [a, b, (a * a - b * b) / 10.0]
    };
    let guides = [
        patch::Guide { way: patch::Way::U, points: (0..=60).map(|i| at(i, 20)).collect(), jump: false, on: Vec::new() },
        patch::Guide { way: patch::Way::V, points: (0..=60).map(|j| at(30, j)).collect(), jump: false, on: Vec::new() },
    ];
    let guided = |w: &Watch| match patch::fit_guided(&m, &all, m.exact(), &guides, w) {
        Ok(p) => Ok(p.patch.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => panic!("refused: {}", e.why()),
    };
    let walls = [
        patch::Guide { way: patch::Way::U, points: (0..=60).map(|i| at(i, 0)).collect(), jump: false, on: Vec::new() },
        patch::Guide { way: patch::Way::V, points: (0..=60).map(|j| at(60, j)).collect(), jump: false, on: Vec::new() },
        patch::Guide { way: patch::Way::U, points: (0..=60).map(|i| at(i, 60)).collect(), jump: false, on: Vec::new() },
        patch::Guide { way: patch::Way::V, points: (0..=60).map(|j| at(30, j)).collect(), jump: false, on: Vec::new() },
    ];
    let drawn = |w: &Watch| match patch::fit_drawn(&m, &all, m.exact(), &walls, w) {
        Ok(p) => Ok(p.patch.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => panic!("refused: {}", e.why()),
    };
    let found = |w: &Watch| match patch::guides_found(&m, &all, 1, w) {
        Ok(g) => Ok(g.len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => panic!("refused: {}", e.why()),
    };
    let fit_found = |w: &Watch| match patch::fit_found(&m, &all, m.exact(), 1, w) {
        Ok(p) => Ok(p.1.patch.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => panic!("refused: {}", e.why()),
    };
    // at a tolerance no net of these facets reaches: the nearest fit, with the two guides
    let near = |w: &Watch| match patch::fit_guided_near(&m, &all, 1e-3 * m.exact(), &guides, w) {
        Ok(p) => Ok(p.patch.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => panic!("refused: {}", e.why()),
    };
    // the two drawn over the facets, by no edges of theirs: the region cut along them
    let over = [over_facets(60, 20, patch::Way::U, false, &at), over_facets(60, 30, patch::Way::V, false, &at)];
    let over_fit = |w: &Watch| match patch::fit_guided(&m, &all, m.exact(), &over, w) {
        Ok(p) => {
            assert_eq!(p.uses, [patch::Use::Used, patch::Use::Used]);
            Ok(p.patch.surface.control().len())
        }
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => panic!("refused: {}", e.why()),
    };
    let runs: [(&str, Run); 11] = [
        ("space", Box::new(|w: &Watch| patch::space(&m, 0, None, None, w).map(|s| s.len()))),
        ("fit", Box::new(fitted)),
        ("fitted again", Box::new(again)),
        ("fit round a hole", Box::new(round_hole)),
        ("guided fit", Box::new(guided)),
        ("fit along curves over its facets", Box::new(over_fit)),
        ("fit laid by hand", Box::new(drawn)),
        ("guides found", Box::new(found)),
        ("fit with the guides found", Box::new(fit_found)),
        ("nearest fit", Box::new(near)),
        ("facets unpinched", Box::new(|w: &Watch| patch::unpinched(&m, &all, w).map(|s| s.len()))),
    ];
    for (name, run) in &runs {
        let start = NOW.load(Relaxed);
        PEAK.store(start, Relaxed);
        let watch = Watch::none();
        let plain = run(&watch).unwrap();
        let real = PEAK.load(Relaxed) - start;
        let ledger = watch.peak();
        let ratio = real as f64 / ledger as f64;
        println!("a patch's {name}: heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "a patch's {name}: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
        assert_eq!(run(&Watch::none().with_quota(ledger)).unwrap(), plain, "{name}");
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (ledger as f64 * share) as usize;
            match run(&Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{name}: {used} held, quota {q}"),
                other => panic!("a patch's {name}: quota {quota} of a peak {ledger}: {other:?}"),
            }
        }
    }
}

/// A linear extrusion's fit (patch::fit_extruded) on a wave of 7200 facets skew to its grid: its ledger follows the
/// heap, at its peak it gives what it gives with no quota, and below it it stops over the quota. So the nearest
/// (patch::fit_extruded_near) on a wave growing along it, which no extrusion holds, and the fit along lines drawn on one
/// square to its grid (patch::fit_extruded_along), along its edges and over its facets.
#[test]
fn an_extrusion_is_counted() {
    use untessellator::patch;
    let _alone = alone();
    let n = 60;
    let kinds = [
        ("fit", 0.0, 0.2, false),
        ("nearest fit", 0.03, 0.2, true),
        ("fit along lines", 0.0, 0.0, false),
        ("fit along lines over its facets", 0.0, 0.0, false),
    ];
    for (name, grow, skew, near) in kinds {
        let at = |i: usize, j: usize| {
            let (a, b) = (10.0 * i as f64 / n as f64, 10.0 * j as f64 / n as f64);
            [a, b, (1.0 + grow * b) * (0.9 * (a + skew * b)).sin()]
        };
        let mut flat = Vec::new();
        for i in 0..n {
            for j in 0..n {
                for tri in [[at(i, j), at(i + 1, j), at(i, j + 1)], [at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]] {
                    flat.extend(tri.iter().flatten());
                }
            }
        }
        let m = Mesh::new(flat).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let lines: Vec<patch::Guide> = [20, 40]
            .iter()
            .filter(|_| skew == 0.0)
            .map(|&i| {
                if name.ends_with("facets") {
                    return over_facets(n, i, patch::Way::V, i == 20, &at);
                }
                patch::Guide { way: patch::Way::V, points: (0..=n).map(|j| at(i, j)).collect(), jump: i == 20, on: Vec::new() }
            })
            .collect();
        let fit = |w: &Watch| match (near, lines.is_empty()) {
            (true, _) => patch::fit_extruded_near(&m, &all, m.exact(), w),
            (false, true) => patch::fit_extruded(&m, &all, m.exact(), w),
            (false, false) => patch::fit_extruded_along(&m, &all, m.exact(), &lines, w).map(|g| {
                assert_eq!(g.uses, [patch::Use::Used, patch::Use::Used]);
                g.patch
            }),
        };
        let run = |w: &Watch| match fit(w) {
            Ok(p) if near != (p.worst > m.exact()) => panic!("{name}: {} from it", p.worst),
            Ok(p) => Ok(p.surface.control().len()),
            Err(patch::Refused::Stopped(e)) => Err(e),
            Err(e) => panic!("refused: {}", e.why()),
        };
        let start = NOW.load(Relaxed);
        PEAK.store(start, Relaxed);
        let watch = Watch::none();
        let plain = run(&watch).unwrap();
        let real = PEAK.load(Relaxed) - start;
        let ledger = watch.peak();
        let ratio = real as f64 / ledger as f64;
        println!("an extrusion's {name}: heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
        assert_eq!(run(&Watch::none().with_quota(ledger)).unwrap(), plain);
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (ledger as f64 * share) as usize;
            match run(&Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{used} held, quota {q}"),
                other => panic!("quota {quota} of a peak {ledger}: {other:?}"),
            }
        }
    }
}

/// The freeform faces read from the facets (painting::patches) on a sheet of 7200 facets with a crease: the ledger follows
/// the heap, at its peak it gives what it gives with no quota, and below it it stops over the quota.
#[test]
fn patches_read_are_counted() {
    let _alone = alone();
    let n = 60;
    let at = |i: usize, j: usize| {
        let (x, y) = (40.0 * i as f64 / n as f64, 30.0 * j as f64 / n as f64);
        [x, y, 5.0 * (0.05 * x).sin() * (0.07 * y + 0.2).sin() + 0.002 * x * y - 0.25 * (x - 20.0).max(0.0)].map(|x| f64::from(x as f32))
    };
    let mut flat = Vec::new();
    for i in 0..n {
        for j in 0..n {
            for tri in [[at(i, j), at(i + 1, j), at(i, j + 1)], [at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]] {
                flat.extend(tri.iter().flatten());
            }
        }
    }
    let m = Mesh::new(flat).unwrap();
    let run = |w: &Watch| {
        let found = painting::patches(&m, FaceTol::ChordAtLeast(5e-5 * m.diagonal), None, w)?;
        Ok(found.iter().map(|p| (p.facets.len(), p.surface.control().len())).collect::<Vec<_>>())
    };
    let start = NOW.load(Relaxed);
    PEAK.store(start, Relaxed);
    let watch = Watch::none();
    let plain = run(&watch).unwrap();
    let real = PEAK.load(Relaxed) - start;
    let ledger = watch.peak();
    assert_eq!(plain.iter().map(|p| p.0).collect::<Vec<_>>(), [m.count / 2; 2]);
    let ratio = real as f64 / ledger as f64;
    println!("patches read: heap {real} bytes, ledger {ledger}: {ratio:.2}");
    assert!((0.5..=2.0).contains(&ratio), "the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
    assert_eq!(run(&Watch::none().with_quota(ledger)).unwrap(), plain);
    for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
        let quota = (ledger as f64 * share) as usize;
        match run(&Watch::none().with_quota(quota)) {
            Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{used} held, quota {q}"),
            other => panic!("quota {quota} of a peak {ledger}: {other:?}"),
        }
    }
}

/// The extrusions read from the facets (painting::extrusions) on a wall of 2400 facets on a curve no line or arc is: the
/// ledger follows the heap, at its peak it gives what it gives with no quota, and below it it stops over the quota.
#[test]
fn extrusions_read_are_counted() {
    let _alone = alone();
    let (n, rows) = (150, 8);
    let at = |i: usize, j: usize| {
        let t = 40.0 * i as f64 / n as f64;
        [t, 3.0 * (0.31 * t).sin() + 0.02 * t * t, 25.0 * j as f64 / rows as f64].map(|x| f64::from(x as f32))
    };
    let mut flat = Vec::new();
    for i in 0..n {
        for j in 0..rows {
            for tri in [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]] {
                flat.extend(tri.iter().flatten());
            }
        }
    }
    let m = Mesh::new(flat).unwrap();
    let run =
        |w: &Watch| painting::extrusions(&m, None, w).map(|e| e.iter().map(|p| (p.facets.len(), p.surface.control().len())).collect::<Vec<_>>());
    let start = NOW.load(Relaxed);
    PEAK.store(start, Relaxed);
    let watch = Watch::none();
    let plain = run(&watch).unwrap();
    let real = PEAK.load(Relaxed) - start;
    let ledger = watch.peak();
    assert_eq!(plain.iter().map(|p| p.0).sum::<usize>(), m.count);
    let ratio = real as f64 / ledger as f64;
    println!("extrusions read: heap {real} bytes, ledger {ledger}: {ratio:.2}");
    assert!((0.5..=2.0).contains(&ratio), "the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
    assert_eq!(run(&Watch::none().with_quota(ledger)).unwrap(), plain);
    for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
        let quota = (ledger as f64 * share) as usize;
        match run(&Watch::none().with_quota(quota)) {
            Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "{used} held, quota {q}"),
            other => panic!("quota {quota} of a peak {ledger}: {other:?}"),
        }
    }
}

/// A solid with patches (a box whose top is two patches across a seam): the solid built (brep::build_watched), its
/// faults (Brep::faults) and its borders judged against the patches (brep::conflicts_located): each one's ledger
/// follows the heap, at its peak it gives what it gives with no quota, and below it it stops over the quota.
#[test]
fn a_solid_with_patches_is_counted() {
    use common::patched::{self, Paint, SIDE, Side};
    let _alone = alone();
    let b = patched::waved(&patched::wave, 24);
    let half = 0.5 * SIDE;
    let top = vec![
        (b.facets(Side::Top, |c| c[0] < half), Paint::Patch, patched::plane(Side::Top)),
        (b.facets(Side::Top, |c| c[0] > half), Paint::Patch, patched::plane(Side::Top)),
    ];
    let (painted, _) = patched::with_top(&b, top);
    let m = &b.mesh;
    let solid = brep::build(m, &painted).unwrap();
    let runs: [(&str, &dyn Fn(&Watch) -> Result<usize, Error>); 3] = [
        ("solid built", &|w| brep::build_watched(m, &painted, w).map(|s| s.faces.len())),
        ("solid's faults", &|w| solid.faults(w).map(|f| f.len())),
        ("conflicts located", &|w| brep::conflicts_located(m, &painted, FaceTol::Chord, w).map(|(c, l)| c.border + l.vertices.len())),
    ];
    for (what, run) in runs {
        let start = NOW.load(Relaxed);
        PEAK.store(start, Relaxed);
        let watch = Watch::none();
        let found = run(&watch).unwrap();
        let real = PEAK.load(Relaxed) - start;
        let ledger = watch.peak();
        let ratio = real as f64 / ledger as f64;
        println!("patches {what}: heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "patches {what}: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
        assert_eq!(run(&Watch::none().with_quota(ledger)).unwrap(), found, "patches {what}");
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (ledger as f64 * share) as usize;
            match run(&Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => assert!(used > q && q == quota, "patches {what}: {used} held, quota {q}"),
                other => panic!("patches {what}: quota {quota} of a peak {ledger}: {other:?}"),
            }
        }
    }
}

/// A curve over a grid of `n` cells a side cut as the tests' sheets are (each cell's diagonal from its (i + 1, j) to its
/// (i, j + 1)), `k` and two fifths of a cell from its side: along the first way (U) or the second, by no vertex, each
/// edge it crosses in order. `at`: the grid's point (i, j).
fn over_facets(n: usize, k: usize, way: untessellator::patch::Way, jump: bool, at: &dyn Fn(usize, usize) -> [f64; 3]) -> untessellator::patch::Guide {
    use untessellator::patch::{Crossing, Way};
    let grid = |along: usize, across: usize| if way == Way::U { at(along, across) } else { at(across, along) };
    let mut on = Vec::new();
    for i in 0..=n {
        on.push(Crossing { ends: [grid(i, k), grid(i, k + 1)], share: 0.4 });
        if i < n {
            on.push(Crossing { ends: [grid(i + 1, k), grid(i, k + 1)], share: 0.4 });
        }
    }
    let points = on.iter().map(|x| [0, 1, 2].map(|q| x.ends[0][q] + x.share * (x.ends[1][q] - x.ends[0][q]))).collect();
    untessellator::patch::Guide { way, points, jump, on }
}
