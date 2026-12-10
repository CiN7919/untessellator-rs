#!/usr/bin/env python3
"""The one-file page: web/dist/untessellator.html, opened from disk with no server. Everything goes inside it: the
style, three.js (each module's source, loaded through an import map of Blob URLs made when the page starts), the
WebAssembly module (base64) and the worker's source (started from a Blob). Run by web/build.sh after the build."""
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
}
sources = {}
for name, path in modules.items():
    text = path.read_text(encoding='utf-8')
    # a relative import cannot resolve from a Blob URL: by the name it is mapped as instead
    text = text.replace("'../utils/BufferGeometryUtils.js'", "'three/addons/utils/BufferGeometryUtils.js'")
    sources[name] = text

page = (web / 'index.html').read_text(encoding='utf-8')
style = (web / 'style.css').read_text(encoding='utf-8')
app = (web / 'app.js').read_text(encoding='utf-8')
worker = (web / 'worker.js').read_text(encoding='utf-8')
wasm = base64.b64encode((web / 'pkg' / 'untessellator_web.wasm').read_bytes()).decode('ascii')


def script_text(s: str) -> str:
    """A script's text that cannot end its <script> element early."""
    return s.replace('</script', '<\\/script').replace('<!--', '<\\!--')


boot = f"""
window.UNTESSELLATOR = {{ wasm: {json.dumps(wasm)}, worker: {json.dumps(worker)} }};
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

page = page.replace('<link rel="stylesheet" href="style.css">', f'<style>\n{style}</style>')
page = re.sub(r'<script type="importmap">.*?</script>\n', '', page, flags=re.S)
page = page.replace('<script type="module" src="app.js"></script>', f'<script>{script_text(boot)}</script>')
out = web / 'dist' / 'untessellator.html'
out.parent.mkdir(exist_ok=True)
out.write_text(page, encoding='utf-8')
print(f'wrote {out} ({out.stat().st_size} bytes)')
