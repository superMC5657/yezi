#!/usr/bin/env python3
"""Create a test-only, derivative view of the exact frozen CatalogService kernels."""
from pathlib import Path
import sys

root, bench = map(Path, sys.argv[1:])
path = root / "crates/yezi-catalog/src/github/catalog_service/search.rs"
source = path.read_text()
start = source.index("impl CatalogService {")
methods = source[start:]
first = methods.index("        let q = query.trim().to_lowercase();")
middle = methods.index("    /// 基于读锁内")
search = methods[first:middle].rstrip().removesuffix("}").rstrip()
search = search.replace("        let store = self.read_store();\n", "")
search = search.replace(
    "for (item, origin) in store.merged() {\n            if category_matches(item, &q) {",
    "for (index, (item, origin)) in store.merged().enumerate() {\n            let cache = folded.map(|rows| &rows[index]);\n            if cache.map_or_else(|| category_matches(item, &q), |row| row.is_category(&q)) {",
)
search = search.replace("let score = search_score(item, &q);", "let score = cache.map_or_else(|| search_score(item, &q), |row| row.score(&q));")
sstart = methods.index("        let derived = store.derived();")
similar = methods[sstart:].rsplit("\n    }\n}", 1)[0]
similar = similar.replace(
    "            // 只保留前 cap 项",
    """            if exhaustive {
                scored.push(Candidate { rank, stars: item.stars, similarity: sim, app: cand_summary, tokens: cand_tokens });
                continue;
            }
            // 只保留前 cap 项""",
)
similar = similar.replace(
    "        let items = scored",
    """        if exhaustive {
            scored.sort_by(|a, b| b.rank.partial_cmp(&a.rank).unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.stars.cmp(&a.stars))
                .then_with(|| a.app.core.id.cmp(&b.app.core.id)));
            scored.truncate(cap);
        }
        let items = scored""",
)
for x in ("let cache = folded", "cache.map_or_else(|| search_score"):
    assert x in search
assert "scored.truncate(cap);" in similar and "scored.push(Candidate" in similar
search = search.replace("Self::project_merged_summary", "CatalogService::project_merged_summary")
similar = similar.replace("Self::project_merged_summary", "CatalogService::project_merged_summary")
body = (bench / "catalog_bench.rs").read_text()
body += "\nfn search_on(store: &super::super::CatalogStore, query: &str, folded: Option<&[Folded]>) -> Vec<AppSummary> {\n" + search + "\n}\n"
body += "\nfn similar_on(store: &super::super::CatalogStore, seed: &SimilarAppSeed<'_>, hidden_ids: &std::collections::HashSet<String>, limit: Option<usize>, exhaustive: bool) -> SimilarAppsPlan {\n" + similar + "\n}\n"
path.with_name("s09_catalog_bench.rs").write_text(body)
path.write_text(source.replace("impl CatalogService {", '#[cfg(test)]\n#[path = "s09_catalog_bench.rs"]\nmod s09_catalog_bench;\n\nimpl CatalogService {', 1))
manifest = root / "crates/yezi-catalog/Cargo.toml"
txt = manifest.read_text()
assert '[dev-dependencies]\n' in txt
manifest.write_text(txt.replace('[dev-dependencies]\n', '[dev-dependencies]\narc-swap = "=1.9.5"\n'))
lock = root / "Cargo.lock"
txt = lock.read_text()
mark = 'name = "yezi-catalog"\nversion = "0.3.0"\ndependencies = [\n'
assert txt.count(mark) == 1 and 'name = "arc-swap"\nversion = "1.9.5"' in txt
lock.write_text(txt.replace(mark, mark + ' "arc-swap",\n'))
