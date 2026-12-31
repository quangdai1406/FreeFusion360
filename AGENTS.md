# AGENTS.md

Workspace rules for `calibr` — pure-Rust parametric 3D CAD, assembly, drawing, and FEA studio on `cadr`, `femr`, `solvr`, and `numr`.

## Architectural Invariants

- **Zero `unsafe`**: `unsafe_code = "forbid"` across the entire workspace.
- **Zero panics**: Deny `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, and `unreachable` across all crates.
- **Strict kernel boundary**: All exact predicates, B-Rep topology, NURBS, SSI, Booleans, constraint solvers, and HLR belong in `cadr`. `calibr` owns parametric feature history, sketching, STEP/CAD interchange, drawings, assemblies, FEA workflow, and desktop UI.
- **Dynamic `numr` runtime & `DType`**: Write every tensor, solver, DFM, Monte Carlo, and GPU-compute routine generic over `R: numr::Runtime` (CPU, CUDA, WGPU) and dynamic `numr::DType` (`F64`, `F32`). Never hardcode a concrete runtime or dtype unless strictly required (exact `f64`/rational predicates in B-Rep topology, or `WgpuRuntime` for swapchain rendering).
- **Single source of truth**: The canonical Git-diffable CST IR is the sole source of truth for design intent. Local caches (`redb`/`rkyv`) stay disposable and gitignored.
- **Serialization formats**: Prefer `rkyv`, `zerompk`, and `sonic-rs` for internal binary/cache/IPC serialization. Use JSON (`sonic-rs` / `serde_json`) only for HTTP, MCP, LSP, or external API endpoints.
- **Strict determinism**: Avoid nondeterministic `HashMap`/`HashSet` iteration in geometry, PTN, IR serialization, and meshing. Reduce parallel `rayon` loops in canonical entity-ID order.
- **Clean crate dependencies**: `calibr-view` must never depend on `calibr-ai`. Keep `calibr-app` at the leaf of the dependency graph.
- **Analytical & fuzz gating**: Gate every geometry op, STEP round-trip, PTN threshold sweep, drawing projection, and FEA study on analytical benchmarks and property/fuzz tests.
- **Student-gate tutorial loop**: Treat every tutorial trajectory as a product-truth test, never just media generation. Render and inspect click-moment and mid-transition frames extracted from `walkthrough.mp4` alongside settled stills (never settled still PNGs alone) from a zero-prior learner's seat; fix every exposed GUI, UX, or kernel gap in product code (never fake steps or prompt workarounds) until zero broken steps remain, then escalate to a harder tutorial. Enforce the **Zero-Magic Reproducibility Rule**: any unshown click, missed button target, teleported dropdown/plane/face pick, or non-scalable control is automatic `BROKEN`.
- **Menu/tool vs execute separation**: Workspace tabs and modeling/simulation tools open their setup panel with explicit `Apply` or `Run` controls; only atomic ribbon controls (`Undo`, `Redo`, `Fit`, `Iso`, `Shading`, `Projection`, `Theme`) execute immediately.

## Public Repo Hygiene

- Never put internal plans, research notes, strategic direction, or dev logs in `README.md`, `docs/`, code comments, or commits. Keep them in gitignored `.agents/prep/`, `research/`, `plans/`, or `devlog/`.
- Commit `Cargo.lock` only when resolved against published crates.io versions. Never commit a `Cargo.lock` generated with local `.cargo/config.toml` `[patch.crates-io]` overrides, `.cargo/config.toml`, machine-local paths, or downstream deployment details.

## Build & Test

- Copy `.cargo/config.toml.example` to `.cargo/config.toml` for local sibling `numr`/`solvr`/`cadr`/`femr` paths.
- Check before committing:
  - `cargo fmt --all --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo doc --workspace --no-deps` (with `RUSTDOCFLAGS="-D warnings"`)
  - `cargo nextest run --workspace --all-targets`
  - `cargo test --workspace --doc`

## Before and after a change

- Before the done card, map the code: find every route the rule touches by search.
- Before replacing existing behaviour, record what it does now in a test. One task changes at most one run path.
- Before code, write a done card: the rule that must hold, every code site found by search, the cases including hostile ones, what is out of scope, and the stop rule.
- A reviewer lists the attack cases before the implementer starts. The same list judges the result. A new finding outside it is a new item unless it is a safety or data-loss risk.
- After a second failed check on one change, stop. Redesign or park it and ask.
- Do not patch `cadr` output in Calibr. Reproduce the fault, then report, warn or refuse.
- Keep at most two changes open, or one when it touches machine safety.
- Run `scripts/ci/local_lint.sh` before pushing. Only its result counts as a local lint pass.
- Do not start an implementer until the reviewer's case list is saved to a file. Put its path in the implementer's prompt. This covers UI and test changes too.
- The done card names the one place where the rule is enforced, and a test that fails if a new site goes around it. If there is no such place, make it first.
- Tests and screenshots drive real actions and never set state by hand. Show the test failing before the fix.
- Report DONE only when every card item is met. Otherwise report PARTIAL and list what is left. Read deviations before review.
- The case file holds only headings and cases, one per line: `C1. text` (also `N1.`, `U1.`). The report holds only headings, the table header `| Case | Evidence | Result |`, its rule line, and one row per case: `| C1 | test name or command | PASS |`, `FAIL` or `NOT RUN`. Notes go in another file.
- Run `python3 scripts/ci/check_cases.py <cases.md> <report.md>` before review. A report it rejects goes back to the implementer and does not use the fix round.
- The reviewer grades each finding blocker or minor. A blocker is a safety fault, lost data, a good output now refused or changed, or a false message. Only a blocker fails the change. Record the minor items.
- A plan is finished only after the code graph and `docs/CODE_INDEX.md` are updated once, `python3 scripts/ci/check_codegraph.py` passes, and the progress file is saved.
