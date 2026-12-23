#!/usr/bin/env python3
"""The one-file page: web/dist/untessellator.html, opened from disk with no server. Everything goes inside it: the
style, three.js and the page's own modules (each module's source, loaded through an import map of Blob URLs made when
the page starts), the WebAssembly module (base64), the worker's source (started from a Blob) and the start screen's
sample part (base64). Run by web/build.sh after the build."""
import base64
import json
import pathlib
import re

web = pathlib.Path(__file__).resolve().parent
three = web / 'vendor' / 'three'
# each module three.js gives the page, by the name it is imported as
modules = {
    'three': three / 'build' / 'three.module.js',
    'three/addons/controls/OrbitControls.js': three / 'examples' / 'jsm' / 'controls' / 'OrbitControls.js',
    'three/addons/loaders/GLTFLoader.js': three / 'examples' / 'jsm' / 'loaders' / 'GLTFLoader.js',
    'three/addons/loaders/STLLoader.js': three / 'examples' / 'jsm' / 'loaders' / 'STLLoader.js',
    'three/addons/utils/BufferGeometryUtils.js': three / 'examples' / 'jsm' / 'utils' / 'BufferGeometryUtils.js',
    'three/addons/lines/LineSegments2.js': three / 'examples' / 'jsm' / 'lines' / 'LineSegments2.js',
    'three/addons/lines/LineSegmentsGeometry.js': three / 'examples' / 'jsm' / 'lines' / 'LineSegmentsGeometry.js',
    'three/addons/lines/LineMaterial.js': three / 'examples' / 'jsm' / 'lines' / 'LineMaterial.js',
}
sources = {}
for name, path in modules.items():
    text = path.read_text(encoding='utf-8')
    # a relative import cannot resolve from a Blob URL: by the name it is mapped as instead
    text = text.replace("'../utils/BufferGeometryUtils.js'", "'three/addons/utils/BufferGeometryUtils.js'")
    for line in ('LineSegments2', 'LineSegmentsGeometry', 'LineMaterial'):
        text = text.replace(f"'../lines/{line}.js'", f"'three/addons/lines/{line}.js'").replace(f"'./{line}.js'", f"'three/addons/lines/{line}.js'")
    sources[name] = text
# the page's own modules beside app.js, mapped by the relative name app.js imports them by (resolved against the page,
# as an inline module's import is)
sources['./brep.js'] = (web / 'brep.js').read_text(encoding='utf-8')
sources['./surfsolid.js'] = (web / 'surfsolid.js').read_text(encoding='utf-8')
# a module the page's own modules import (not app.js): a relative import cannot resolve from a Blob URL, so by a bare
# name the map gives, in each module that imports it
shared = {'./brepdraw.js': 'untessellator/brepdraw.js'}
for relative, bare in shared.items():
    sources[bare] = (web / relative).read_text(encoding='utf-8')
sources['./edit.js'] = (web / 'edit.js').read_text(encoding='utf-8')
sources['./navcube.js'] = (web / 'navcube.js').read_text(encoding='utf-8')
sources['./pan.js'] = (web / 'pan.js').read_text(encoding='utf-8')
sources['./barriers.js'] = (web / 'barriers.js').read_text(encoding='utf-8')
sources['./seam.js'] = (web / 'seam.js').read_text(encoding='utf-8')
sources['./curve.js'] = (web / 'curve.js').read_text(encoding='utf-8')
sources['./store.js'] = (web / 'store.js').read_text(encoding='utf-8')
sources['./hints.js'] = (web / 'hints.js').read_text(encoding='utf-8')
sources['./steps.js'] = (web / 'steps.js').read_text(encoding='utf-8')
sources['./shapes.js'] = (web / 'shapes.js').read_text(encoding='utf-8')
sources['./lines.js'] = (web / 'lines.js').read_text(encoding='utf-8')

for name in [n for n in sources if n.startswith('./')]:
    for relative, bare in shared.items():
        sources[name] = sources[name].replace(f"from '{relative}'", f"from '{bare}'")
page = (web / 'index.html').read_text(encoding='utf-8')
style = (web / 'style.css').read_text(encoding='utf-8')
app = (web / 'app.js').read_text(encoding='utf-8')
worker = (web / 'worker.js').read_text(encoding='utf-8')
build = json.loads((web / 'pkg' / 'build.json').read_text(encoding='utf-8'))
wasm = base64.b64encode((web / 'pkg' / 'untessellator_web.wasm').read_bytes()).decode('ascii')
# the sample part: nothing can be fetched from a page opened from disk
sample = base64.b64encode((web / 'pkg' / 'SampleBracket.stl').read_bytes()).decode('ascii')


def script_text(s: str) -> str:
    """A script's text that cannot end its <script> element early."""
    return s.replace('</script', '<\\/script').replace('<!--', '<\\!--')


boot = f"""
window.UNTESSELLATOR = {{ wasm: {json.dumps(wasm)}, worker: {json.dumps(worker)}, build: {json.dumps(build)}, sample: {json.dumps(sample)} }};
// three.js: each module as a Blob, an import map naming them, then the page's own module
(() => {{
  const sources = {json.dumps(sources)};
  const imports = {{}};
  for (const [name, text] of Object.entries(sources)) imports[name] = URL.createObjectURL(new Blob([text], {{ type: 'text/javascript' }}));
  const map = document.createElement('script');
  map.type = 'importmap';
  map.textContent = JSON.stringify({{ imports }});
  document.head.append(map);
  const app = document.createElement('script');
  app.type = 'module';
  app.textContent = {json.dumps(app)};
  document.body.append(app);
}})();
"""

# its own policy: no request at all. Its modules and worker are Blobs, and without a worker app.js evaluates the
# worker's source on the page ('unsafe-eval')
policy = ("default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' blob:; style-src 'unsafe-inline'; "
          "img-src data: blob:; connect-src 'none'; worker-src blob:; base-uri 'none'; form-action 'none'")
page, found = re.subn(r'(<meta http-equiv="Content-Security-Policy" content=")[^"]*', lambda m: m[1] + policy, page)
if found != 1:
    raise SystemExit('bundle.py: index.html has no Content-Security-Policy to replace')
page = page.replace('<link rel="stylesheet" href="style.css">', f'<style>\n{style}</style>')
page = re.sub(r'<script type="importmap">.*?</script>\n', '', page, flags=re.S)
page = page.replace('<script type="module" src="app.js"></script>', f'<script>{script_text(boot)}</script>')
out = web / 'dist' / 'untessellator.html'
out.parent.mkdir(exist_ok=True)
out.write_text(page, encoding='utf-8')
print(f'wrote {out} ({out.stat().st_size} bytes)')
