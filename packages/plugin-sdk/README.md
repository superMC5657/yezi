# @yezi/plugin-sdk

See the [author guide](../../docs/guides/plugin-sdk.md) for the API and development workflow.

From the repository root, run `bun packages/plugin-sdk/create.ts <empty-directory>` to create an independent project. Append `--api=2` for the v2 template with structured options, required settings, preflight and typed inputs. Tooling requires Bun 1.5.0.

The [comparison](fixtures/selection-v2.ts) and [license grouping](fixtures/licenses-v2.ts) examples read only the fields declared by their commands. The [fixed-client test](../../scripts/test-windows-plugin-runtime.ps1) creates independent archives with random IDs after building the two Windows clients. The examples are test inputs and are never bundled with the app.

For the offline two-plugin acceptance fixture, run these commands after recording both client hashes.

```sh
cd packages/plugin-sdk
bun install --frozen-lockfile --ignore-scripts
bun run typecheck
bun test
bun run acceptance <empty-directory>
```

The fixture prints its generated IDs and writes `a.zip`, `b.zip`, `upgrade.zip` (a v1.1.0), and `a/dist/dev` for manual reload. Both plugins expose `echo` on README and `changes` on changelogs. Use the dynamic setting `mode` and text setting `delay_ms` to exercise failures. Run only in an isolated test profile.
