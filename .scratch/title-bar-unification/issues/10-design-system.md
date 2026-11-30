# 10 — design system: the five rules as the family rule

Status: resolved
Category: enhancement
Blocked by: 06, 07, 08, 09

## Acceptance

`docs/agents/design-system.md` gains a **Title bar** subsection that states
the five rules as the family's, so the next agent reads the rule instead of
re-deriving it from five apps:

- the lockup (`about::glyph` + `shell::wordmark`, one lowercase token, no
  hyphen, no graphite tile in the bar);
- the sibling row in suite order, and that each app draws only what it can
  launch;
- the three separators and where they sit;
- the flush window cluster, zero gap, and **why the bar's left inset lives on
  the left column** — the centring consequence is the part a future reader
  would otherwise undo;
- the platform rule: minimize on Hyprland absent, zoom on a floating Wayland
  surface absent, both following "a control that cannot act is not drawn".

It also joins the existing **Panel toggle** bullet's neighbourhood rather than
starting a new section far from the chrome rules.

Two facts get recorded explicitly, because both look like bugs otherwise:

- The OS window title keeps Title Case (`Warp Station`) while the bar reads
  `warpstation` — the wordmark is a lockup, the OS title is a sentence in a
  window list.
- The About screen keeps its two-tone tiled marks; only the title bar draws
  bare glyphs.

## Verify

```sh
python3 scripts/meta/check-docs.py
```

## Files

- `docs/agents/design-system.md`

## Notes

`docs/agents/design-system.md` is the design source of truth and is listed in
`AGENTS.md` under the docs map, so it needs no new pointer — only the section.

When the whole change has landed, `plans/title-bar-unification.md` and
`.scratch/title-bar-unification/` are deleted together: the suite's `plans/`
README treats a plan as a working file, and the intent doc in
`docs/intent/` is the durable record. Fold anything still useful into the
design-system section first.
