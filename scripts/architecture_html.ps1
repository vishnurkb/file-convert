# Regenerates docs/architecture.html from docs/architecture.md with the vendored pandoc.
# The HTML is a snapshot: edit the markdown, then run this. check_docs.py flags a stale HTML.
# Mermaid blocks become <pre class="mermaid">; when the CDN is unreachable the diagram source
# stays readable in place.
$ErrorActionPreference = 'Stop'
$root   = Split-Path -Parent $PSScriptRoot
$pandoc = Join-Path $root 'tools\pandoc\pandoc.exe'
if (-not (Test-Path $pandoc)) { throw "pandoc not found at $pandoc - run scripts\setup_tools.ps1" }
$md   = Join-Path $root 'docs\architecture.md'
$html = Join-Path $root 'docs\architecture.html'
$head = Join-Path $env:TEMP ('fc-arch-head-' + [guid]::NewGuid().ToString('N').Substring(0,8) + '.html')
@'
<style>
:root { color-scheme: light dark; --fg:#1d1d1f; --bg:#fbfbfd; --mut:#6e6e73; --line:#d2d2d7; --code:#f2f2f5; }
@media (prefers-color-scheme: dark) { :root { --fg:#e8e8ed; --bg:#161618; --mut:#a1a1a6; --line:#3a3a3c; --code:#232326; } }
body { font: 16px/1.55 "Segoe UI", system-ui, sans-serif; color: var(--fg); background: var(--bg); max-width: 72rem; margin: 2rem auto; padding: 0 1.5rem; }
h1, h2, h3 { line-height: 1.2; } h2 { margin-top: 2.5rem; border-bottom: 1px solid var(--line); padding-bottom: .3rem; }
table { border-collapse: collapse; width: 100%; font-size: .92rem; margin: 1rem 0; }
th, td { border: 1px solid var(--line); padding: .45rem .6rem; text-align: left; vertical-align: top; }
th { background: var(--code); }
code { background: var(--code); padding: .08rem .3rem; border-radius: 4px; font-size: .9em; }
pre { background: var(--code); padding: 1rem; border-radius: 8px; overflow-x: auto; }
pre code { background: none; padding: 0; }
pre.mermaid { background: transparent; text-align: center; }
</style>
<script type="module">
try {
  const m = await import('https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs');
  const dark = matchMedia('(prefers-color-scheme: dark)').matches;
  m.default.initialize({ startOnLoad: false, theme: dark ? 'dark' : 'default' });
  for (const pre of document.querySelectorAll('pre.mermaid')) { pre.textContent = pre.textContent; }
  await m.default.run({ querySelector: 'pre.mermaid' });
} catch (e) { console.warn('Mermaid not loaded; diagrams shown as source.', e); }
</script>
'@ | Set-Content -Path $head -Encoding utf8
try {
  & $pandoc $md --from gfm --to html5 --standalone --metadata title="File Convert - architecture" `
    --include-in-header $head --output $html
  if ($LASTEXITCODE -ne 0) { throw "pandoc failed ($LASTEXITCODE)" }
} finally { Remove-Item $head -ErrorAction SilentlyContinue }
Write-Host "wrote $html"
