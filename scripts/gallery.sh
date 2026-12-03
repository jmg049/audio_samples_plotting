#!/usr/bin/env bash
# Runs every example and builds a gallery of the plots they draw:
# target/gallery/index.html, with each example's pages in a folder of its name.
#
#   scripts/gallery.sh            # then open target/gallery/index.html
#   scripts/gallery.sh waveform   # only the examples whose names contain "waveform"
#
# The pages load Plotly.js from its CDN, so viewing them needs network access.
set -euo pipefail

cd "$(dirname "$0")/.."
out="target/gallery"
mkdir -p "$out"
filter="${1:-}"

for path in examples/*.rs; do
    name="$(basename "$path" .rs)"
    if [[ -n "$filter" && "$name" != *"$filter"* ]]; then
        continue
    fi
    echo "running $name"
    rm -rf "${out:?}/${name:?}"
    AUDIO_SAMPLES_EXAMPLE_PLOTS="$out/$name" cargo run --quiet --features educational --example "$name" >/dev/null
done

# One section per example, one framed plot per page it wrote.
{
    echo '<!doctype html><html lang="en"><head><meta charset="utf-8">'
    echo '<title>audio_samples_plotting gallery</title>'
    echo '<style>body{font-family:sans-serif;margin:2em;max-width:1400px}'
    echo 'iframe{width:100%;height:560px;border:1px solid #ddd;margin-bottom:0.5em}'
    echo 'h2{margin-top:2em}</style></head><body>'
    echo '<h1>audio_samples_plotting gallery</h1>'
    echo '<p>Each plot comes from the example named above it, in <code>examples/</code>.</p>'
    for path in examples/*.rs; do
        name="$(basename "$path" .rs)"
        [[ -d "$out/$name" ]] || continue
        echo "<h2>$name</h2>"
        for page in "$out/$name"/*.html; do
            [[ -f "$page" ]] || continue
            file="$name/$(basename "$page")"
            echo "<p><a href=\"$file\">$(basename "$page" .html)</a></p>"
            echo "<iframe loading=\"lazy\" src=\"$file\"></iframe>"
        done
    done
    echo '</body></html>'
} > "$out/index.html"

echo "gallery: $out/index.html"
