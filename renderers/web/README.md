# Demo web renderer

Not part of Probata. Probata produces views as data (`probata.views/0`); this static page draws them. No server, no dependencies.

```sh
cargo run -q -- view examples > /tmp/views.json      # then drop the file on the page
# or, to open it already loaded:
(printf 'window.PROBATA_VIEWS = '; cargo run -q -- view examples; printf ';') > renderers/web/views.js
open -a "Google Chrome" renderers/web/index.html
```

`views.js` is generated and ignored by git.
