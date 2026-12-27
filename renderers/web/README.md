<!-- spec: clients/reviewers-can-inspect-changes-and-their-evidence-offline/offline-renderer-inputs -->

# Demo web renderers

Not part of Probata. Probata produces data; these static pages draw it. No server, no dependencies.

## `index.html`: the views

```sh
probata view examples/shop > /tmp/views.json      # then drop the file on the page
# or, to open it already loaded:
(printf 'window.PROBATA_VIEWS = '; probata view examples/shop; printf ';') > renderers/web/views.js
open -a "Google Chrome" renderers/web/index.html
```

## `review.html`: levels and changes

Draws `probata.graph/0`. **Overview** groups rules by component. Open a component to read
the rule list and its decisions, then a rule to inspect its evidence. The
detail groups test locations and optional artifact metadata by what runs the tests. **Change review**: with a graph made with
`--against <git-rev>`, every spec and decision is a sheet with its mark (new, changed with each
field as it was and as it is, removed and struck), the unchanged ones fold into one line per
component, and the tests and judgements the change re-opens come first.

```sh
probata graph examples/shop/specs --root examples/shop --against HEAD~1 > /tmp/graph.json   # drop it on the page
# or, to open it already loaded:
(printf 'window.PROBATA_GRAPH = '; probata graph examples/shop/specs --root examples/shop --against HEAD~1; printf ';') > renderers/web/graph.js
open -a "Google Chrome" renderers/web/review.html
```

`sample/graph.json` is the shop's graph marked against the commit before its last spec change.
`views.js` and `graph.js` are generated and ignored by git.
