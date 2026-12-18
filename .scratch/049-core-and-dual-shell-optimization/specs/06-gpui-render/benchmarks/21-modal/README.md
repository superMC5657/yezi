# Warmed modal diagnosis: disposable source overlay

This directory does not alter any tracked source. The nominal source is the proven mounted #21 candidate before adding this overlay. The overlay adds one TestPlatform test, a test-only legacy slot selector, a test-only Settings observer selector, and a test-only typed modal event scoped exactly to RulesManager. The actual ModalHost stack synchronization, MainShell, Settings content, GPUI window, action dispatch, Tab, Escape and paint paths run; no fake renderer or mocked focus is used.

- Run prepare.py /tmp/yezi-21-diag-… in a newly archived source only. Record original source commit/pure patch SHA, overlay SHA, Cargo command, actual ELF SHA and test target.
- run.py same-elf same-elf out --blocks 3 runs same-ELF nominal A/A, legacy shell-only A/B (only mount predicate changed), and causal interventions skip-settings and modal-only, with order rotated and home separated for each fresh process. A distinct exact pre-#21 ELF can optionally be used in the first argument, where B then means the full exact pre-#21 source. Two ELFs are not needed to isolate the shell mount predicate.
- In each process the real Settings route stays in place through 4 warm and 8 sampled modal round trips. Each sample separately times open+draw, simulated Tab+draw, and simulated Escape+draw, and actually checks focus confinement/restoration and disappearance of the closed child. The trace separately records Settings observer calls, Settings draws, ViewShell observations/draws, modal and shell draws and paint; a host-only empty wake and true data-update positive control distinguish routing from no-op draws.
- skip-settings suppresses only the explicit Settings observer notify, not the broader ViewShell invalidation. modal-only narrows RulesManager open/close to the real ModalHost and deliberately leaves the normal focus logic alone. A combined settings+modal test sends both events and must still display updated controls.
- Source fact to test, not a measured result: the fixed GPUI 0.3 Window::focus calls Window::refresh when focus changes; cache reuse checks !window.refreshing. Even a scoped modal event may still redraw Settings on genuine focus transitions. Do not narrow production notification domains if the causal test shows no meaningful benefit; retain install gate safety.

No Cargo build or timed run during another ticket's exclusive CPU/blocking target window. No native desktop/GPU/window presentation claim.

## One command

From the repository containing the accepted #21 source, with normal YeZi Linux build dependencies installed:

    bash .scratch/049-core-and-dual-shell-optimization/specs/06-gpui-render/benchmarks/21-modal/reproduce.sh <revision-with-21> /tmp/yezi-21-new-results

Use a new result directory. The launcher exports a fresh temporary source, adds the diagnostic only there, builds one locked, unoptimized GPUI test ELF, and runs three alternating blocks on it. It does not touch the checked-out files or shared target. An optional third argument, --prepare-only, prints the archive path and exits before Cargo. If you need to reuse dependency objects, set YEZI21_REPRO_TARGET to an empty target or a dedicated target previously used for the same source, never a shared or concurrently used target.

Read result.json for each phase's by-process median, pooled p95, paired deltas, control assertions and ELF digest. The 15 per-process logs retain raw samples, including rejected timing hypotheses and outliers. Smoke/diagnostic test selection is not the product regression suite. Reproducing the product gate on the Dot cloud requires only the three local single-instance socket exclusions; on normal Linux/Windows/macOS systems use the regular suite without those exclusions.
