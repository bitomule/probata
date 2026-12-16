# Accessibility tree runner for Probata methods

Install this folder as `extensions/ui-tree` with `probata install extensions/ui-tree`.
The extension declares the `ui-tree/diff` capability: a rule about a screen is
proven by the accessibility tree of that screen (its buttons, texts and
controls, each with its role and label) before and after the change. The same
two trees always give the same verdict. It needs git and Python 3 with the
standard library. Run its own tests with `python3 -B extensions/ui-tree/test_ui_tree.py`;
they use a fake capture program and need no app.

```gherkin
Feature: Checkout

  @ui
  Scenario: Pay with a coupon
    When a buyer opens checkout
    Then a coupon button sits beside the pay button
```

```toml
# probata.toml
[method.ui]
uses = "ui-tree/diff"

[runner.ui]
path = "extensions/ui-tree/probata-ui-tree"
command = ["tools/capture-screens"]
base = "origin/main"
inputs = ["app/**", "tools/capture-screens"]
timeout = "20min"
```

## What the rule expects

The rule's mark sits in a `.uitree` file, as a comment on its first line: a
`#`, then `spec: checkout/pay-with-a-coupon [ui]`. The file names a screen and
the nodes expected on it, one per line, each starting with a sign:

- `+` the node appears: it is on the branch and not at the base;
- `-` the node disappears: it is at the base and not on the branch;
- `=` the node stays: it is in both.

```text
screen: checkout
+ button "Use a coupon" #coupon
= button "Pay" #pay -> receipt
- text "Loading" [busy]
```

A file can list several screens, each under its own `screen:` line. Lines that
start with `#` or `//` are comments. The check passes only when every line holds.

A node of an expected line matches a node of the tree when every part the line
gives is equal: the role always, and the label, the id, the states and the
destination when the line has them. A line without `[...]` matches any states;
`[]` matches a node without states.

## The tree

The capture command writes one text file per screen, `<screen>.tree`, one node
per line, indented by two spaces per level:

```text
screen "Checkout"
  heading "Checkout"
  button "Pay" #pay [disabled] -> receipt
  list #items
    row "Pen"
```

A node is `<role> "<label>" #<id> [states] -> <screen>`, every part after the
role optional and in that order. A label escapes `"`, `\`, a line break and a
tab as `\"`, `\\`, `\n` and `\t`. `-> <screen>` names the screen the node
opens. There are no coordinates or colours: a change of layout or theme does
not change the tree. Screen ids are lowercase letters, digits, `.`, `_` and `-`.

Roles: `alert`, `app`, `button`, `cell`, `checkbox`, `dialog`, `field`, `grid`,
`group`, `heading`, `image`, `link`, `list`, `menu`, `menuitem`, `navbar`,
`picker`, `popup`, `progress`, `radio`, `row`, `screen`, `scroll`,
`searchfield`, `securefield`, `sheet`, `slider`, `stepper`, `switch`, `tab`,
`tabbar`, `table`, `text`, `toolbar`, `webview`, `window`.

States: `busy`, `checked`, `collapsed`, `disabled`, `expanded`, `focused`,
`invalid`, `mixed`, `readonly`, `required`, `selected`, `unchecked`.

## The capture command

`command` is the program and its arguments, run from the project root without a
shell. It launches the app, opens each screen asked and writes `<screen>.tree`,
and `<screen>.png` when it can, into a folder. It reads:

- `PROBATA_UI_TREE_OUT`: the folder to write into;
- `PROBATA_UI_TREE_SCREENS`: the screen ids, separated by spaces;
- `PROBATA_UI_TREE_COMMIT` and `PROBATA_UI_TREE_SIDE` (`base` or `head`): the
  commit it captures and which side it is.

A command that exits with an error, a screen with no tree on the branch or a
tree that cannot be read fails the check, with the reason in its detail. A
screen the base has no tree for is new: only `+` lines can hold on it. The
command must exist at the base commit too: land it before the first rule that
uses it.

## Base and branch

`base` (default `origin/main`) names the branch the work starts from; the base
commit is `git merge-base HEAD <base>`. The runner captures the branch, checks
the base commit out in the same work tree, captures it and checks the branch out
again, after a failure or a stop too. It refuses a work tree with changes that
are not committed, since the checkout would carry them into the base.

The captures go under `.probata/runs/media/ui-tree`, which git ignores. The
capture of the base is kept per commit and per command, twenty commits at most,
so a second run on the same base captures only the branch. A failed capture is
not kept. Both trees and both images are the check's artifacts, and its detail
names the base and the branch commits.

## When the check is asked again

Probata asks again when a file the check rests on changes: the rule, the
`.uitree` file, the settings and the runner's `inputs`. Name in `inputs` every
file the capture rests on (the app's sources, the capture command). A rebase
onto a base that changed any of them changes them on the branch too, so the
check runs again and captures the new base.

Limit: Probata does not keep the base commit in what it records. A rebase onto
a base whose changes leave every input of the branch as it was (another branch
made the same change, or a conflict kept the branch's version) keeps the
verdict of the old base until an input changes.
