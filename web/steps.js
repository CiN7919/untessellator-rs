// The workflow's steps on the bar under the top one (Barriers, Paint, Edit, Check, Export): what each says under its
// button and which one to do next, from the page's state (app.js, stepsShow). No imports, no page, so Node tests it
// (steps.test.mjs).

const count = (n, one) => `${n} ${one}${n === 1 ? '' : 's'}`;

// the seams a painting was made with, as a word to compare: `pairs` as the painter takes them (barriers.js, pairs), the
// same for the same seams in any order; '' for none, and for the classic pipeline (`flow` 0), which reads none
export function seamKey(pairs, flow) {
  if (!pairs.length || flow === 0) return '';
  const words = [];
  for (let i = 0; i < pairs.length; i += 2) words.push(`${Math.min(pairs[i], pairs[i + 1])}-${Math.max(pairs[i], pairs[i + 1])}`);
  return words.sort().join(' ');
}

// `s`: open (a file is), running (a painting), seams (their count), painted (a painting is shown), groups (its count),
// fields (they differ from the painting's), seamsMoved (so do the seams), edited (it was edited by hand), editing (Edit
// is on), pending (with edits not applied), and the solid's: building, refused (why there is none), info (the solid
// built: `blockers`, `demoted`), outdated (one was built, of the painting before the last change).
// Answers, a step each, { text, tone, title }: `tone` ok, warn, old (made before something it depends on changed) or '';
// `next`: the step to do next, or null
export function stepsOf(s) {
  const says = (text, tone = '', title = text) => ({ text, tone, title });
  const stale = s.painted && (s.fields || s.seamsMoved);
  const out = {
    barriers: s.seams ? says(count(s.seams, 'seam')) : says('optional'),
    paint: s.running ? says('painting…')
      : !s.painted ? says(s.open ? 'not painted' : 'no file')
      : s.seamsMoved ? says('seams changed', 'old', 'The seams changed since this painting: paint again to use them')
      : s.fields ? says('settings changed', 'old', 'The tolerances or the pipeline changed since this painting: paint again to use them')
      : says(count(s.groups, 'group'), 'ok'),
    edit: s.pending ? says('not applied', 'old', 'Edits not applied yet: leaving Edit applies them')
      : s.editing ? says('editing')
      : s.painted && s.edited ? says('edited', 'ok', 'The painting shown was edited by hand')
      : says('optional'),
    check: says(''),
    export: says(''),
    next: null,
  };
  const bad = s.info?.blockers?.length ?? 0;
  if (s.painted && !s.running) {
    if (s.building) { out.check = says('building…'); }
    else if (s.pending) out.check = says('not checked');
    else if (s.refused) {
      out.check = says('no solid', 'warn', `No solid: ${s.refused}`);
      out.export = says('no solid', 'warn', `No solid: ${s.refused}`);
    } else if (s.info) {
      out.check = bad ? says('not valid', 'warn', `Not a valid solid: ${s.info.blockers.join('; ')}`)
        : s.info.demoted > 0 ? says(`valid, ${s.info.demoted} as facets`, 'ok', `A valid solid; ${count(s.info.demoted, 'face')} left as facets`)
        : says('valid solid', 'ok');
      out.export = bad ? says('not valid', 'warn', 'The file would be no valid solid') : says('ready', 'ok');
    } else out.check = s.outdated ? says('out of date', 'old', 'The painting changed since it was checked') : says('not checked');
  }
  if (s.open && !s.running && !s.building) {
    out.next = !s.painted ? (s.editing ? null : 'paint')
      : s.pending ? 'check'
      : stale ? 'paint'
      : s.refused ? null
      : !s.info ? 'check'
      : bad ? (s.editing ? null : 'edit') : 'export';
  }
  return out;
}
