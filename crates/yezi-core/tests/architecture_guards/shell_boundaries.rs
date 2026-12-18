//! Source guards for the production Rust modules of the two shells.
//! This is a regression guard, not full Rust resolution or macro expansion.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use syn::{
    parse::Parser,
    punctuated::Punctuated,
    visit::{self, Visit},
    Attribute, Expr, Item, ItemFn, Meta, Pat, Stmt, Token, UseTree,
};

const TAURI: &str = "apps/tauri/src-tauri/src/";
const GPUI: &str = "apps/gpui/src/";
const COMMANDS: &str = "apps/tauri/src-tauri/src/commands.rs";
const TAURI_WINDOW: &str = "apps/tauri/src-tauri/src/window_size.rs";
const TAURI_MAIN: &str = "apps/tauri/src-tauri/src/lib.rs";
const GPUI_MAIN: &str = "apps/gpui/src/main.rs";
const GPUI_RUNTIME: &str = "apps/gpui/src/app_runtime.rs";
const GPUI_THEME: &str = "apps/gpui/src/theme/mod.rs";
const GPUI_WINDOW: &str = "apps/gpui/src/window.rs";
const BRIDGES: &[(&str, &str)] = &[
    ("apps/tauri/src-tauri/src/event_bridge.rs", "spawn"),
    (GPUI_RUNTIME, "spawn_core_event_pump"),
];

fn meta_list(meta: &syn::MetaList) -> Vec<Meta> {
    Punctuated::<Meta, Token![,]>::parse_terminated
        .parse2(meta.tokens.clone())
        .expect("invalid cfg predicate")
        .into_iter()
        .collect()
}

/// (possibly true, possibly false) with test=false. Retain Windows, release,
/// and optional-feature code even when running the guard on Linux in debug.
fn production_cfg(meta: &Meta) -> (bool, bool) {
    match meta {
        Meta::Path(p) if p.is_ident("test") => (false, true),
        Meta::List(list) if list.path.is_ident("all") => meta_list(list)
            .iter()
            .map(production_cfg)
            .fold((true, false), |(t, f), (a, b)| (t && a, f || b)),
        Meta::List(list) if list.path.is_ident("any") => meta_list(list)
            .iter()
            .map(production_cfg)
            .fold((false, true), |(t, f), (a, b)| (t || a, f && b)),
        Meta::List(list) if list.path.is_ident("not") => {
            let (t, f) = production_cfg(&meta_list(list)[0]);
            (f, t)
        }
        _ => (true, true),
    }
}

fn production(attrs: &[Attribute]) -> bool {
    attrs.iter().all(|attr| {
        !attr.path().is_ident("cfg")
            || production_cfg(&attr.parse_args::<Meta>().expect("invalid cfg attribute")).0
    })
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(x) => &x.attrs,
        Item::Fn(x) => &x.attrs,
        Item::Impl(x) => &x.attrs,
        Item::Macro(x) => &x.attrs,
        Item::Mod(x) => &x.attrs,
        Item::Static(x) => &x.attrs,
        Item::Trait(x) => &x.attrs,
        Item::Use(x) => &x.attrs,
        _ => &[],
    }
}

fn read_modules(root: &Path) -> BTreeMap<String, syn::File> {
    fn load(
        root: &Path,
        shell: &Path,
        file: PathBuf,
        dirs: PathBuf,
        files: &mut BTreeMap<String, syn::File>,
    ) {
        let file = file
            .canonicalize()
            .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        assert!(
            file.starts_with(shell),
            "production module leaves shell source tree: {}",
            file.display()
        );
        let rel = file
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if files.contains_key(&rel) {
            return;
        }
        let content = std::fs::read_to_string(&file).unwrap();
        let ast = syn::parse_file(&content).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let entries = if production(&ast.attrs) {
            ast.items.clone()
        } else {
            Vec::new()
        };
        files.insert(rel, ast);
        walk(root, shell, &entries, file.parent().unwrap(), &dirs, files);
    }

    fn walk(
        root: &Path,
        shell: &Path,
        items: &[Item],
        parent: &Path,
        dirs: &Path,
        files: &mut BTreeMap<String, syn::File>,
    ) {
        for item in items {
            let Item::Mod(module) = item else { continue };
            if !production(&module.attrs) {
                continue;
            }
            let name = module.ident.to_string();
            let sub = dirs.join(&name);
            if let Some((_, items)) = &module.content {
                walk(root, shell, items, &sub, &sub, files);
                continue;
            }
            let override_path = module.attrs.iter().find_map(|attr| {
                if let Meta::NameValue(v) = &attr.meta {
                    if v.path.is_ident("path") {
                        if let Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Str(s),
                            ..
                        }) = &v.value
                        {
                            return Some(parent.join(s.value()));
                        }
                    }
                }
                None
            });
            let (file, child_dir) = if let Some(path) = override_path {
                let child = path.parent().unwrap().to_path_buf();
                (path, child)
            } else {
                let flat = dirs.join(format!("{name}.rs"));
                let nested = sub.join("mod.rs");
                assert_ne!(
                    flat.is_file(),
                    nested.is_file(),
                    "module {name} needs exactly one file below {}",
                    dirs.display()
                );
                (if flat.is_file() { flat } else { nested }, sub)
            };
            load(root, shell, file, child_dir, files);
        }
    }

    let root = root.canonicalize().unwrap();
    let mut files = BTreeMap::new();
    for (prefix, base) in [(TAURI, "lib.rs"), (TAURI, "main.rs"), (GPUI, "main.rs")] {
        let dir = root.join(prefix);
        load(&root, &dir, dir.join(base), dir.clone(), &mut files);
    }
    files
}

type Aliases = BTreeMap<String, Vec<String>>;

fn segments(path: &syn::Path) -> Vec<String> {
    path.segments.iter().map(|s| s.ident.to_string()).collect()
}

fn names(path: &[String]) -> Vec<&str> {
    path.iter().map(String::as_str).collect()
}

fn record_import(tree: &UseTree, base: &mut Vec<String>, out: &mut Aliases) {
    match tree {
        UseTree::Path(path) => {
            base.push(path.ident.to_string());
            record_import(&path.tree, base, out);
            base.pop();
        }
        UseTree::Name(name) => {
            let mut target = base.clone();
            let name = name.ident.to_string();
            let alias = if name == "self" {
                target.last().cloned().unwrap_or(name)
            } else {
                target.push(name.clone());
                name
            };
            out.insert(alias, target);
        }
        UseTree::Rename(name) => {
            let mut target = base.clone();
            if name.ident != "self" {
                target.push(name.ident.to_string());
            }
            out.insert(name.rename.to_string(), target);
        }
        UseTree::Group(group) => {
            for item in &group.items {
                record_import(item, base, out);
            }
        }
        // Only explicit imports can be resolved without the compiler.
        UseTree::Glob(_) => {}
    }
}

fn bindings(pat: &Pat) -> Vec<String> {
    #[derive(Default)]
    struct Names(Vec<String>);
    impl<'a> Visit<'a> for Names {
        fn visit_pat_ident(&mut self, pat: &'a syn::PatIdent) {
            self.0.push(pat.ident.to_string());
            visit::visit_pat_ident(self, pat);
        }
    }
    let mut seen = Names::default();
    seen.visit_pat(pat);
    seen.0
}

fn strip(expr: &Expr) -> &Expr {
    match expr {
        Expr::Paren(e) => strip(&e.expr),
        Expr::Group(e) => strip(&e.expr),
        _ => expr,
    }
}

fn expr_segments(expr: &Expr) -> Option<Vec<String>> {
    if let Expr::Path(p) = strip(expr) {
        p.qself.is_none().then(|| segments(&p.path))
    } else {
        None
    }
}

fn direct_worker(path: &[String]) -> bool {
    matches!(
        names(path).as_slice(),
        ["tokio", "task", "spawn_blocking"] | ["tauri", "async_runtime", "spawn_blocking"]
    )
}

/// Recognize a private wrapper that dispatches exactly one worker and awaits
/// its result. Only a parameter whose use is proved inside the worker grants
/// authorization to an inline closure passed at that argument position.
fn worker_parameter(item: &ItemFn) -> Option<usize> {
    if item.sig.asyncness.is_none() || !matches!(item.vis, syn::Visibility::Inherited) {
        return None;
    }
    let [Stmt::Expr(Expr::Try(ret), None)] = item.block.stmts.as_slice() else {
        return None;
    };
    let Expr::MethodCall(map) = strip(&ret.expr) else {
        return None;
    };
    let Expr::Await(join) = strip(&map.receiver) else {
        return None;
    };
    let Expr::Call(spawn) = strip(&join.base) else {
        return None;
    };
    if map.method != "map_err"
        || spawn.args.len() != 1
        || !expr_segments(&spawn.func).is_some_and(|p| direct_worker(&p))
    {
        return None;
    }
    let worker = strip(&spawn.args[0]);
    struct Uses<'a> {
        name: &'a str,
        refs: usize,
        calls: usize,
        nested: usize,
        rebound: bool,
    }
    impl<'a> Visit<'a> for Uses<'_> {
        fn visit_pat_ident(&mut self, pat: &'a syn::PatIdent) {
            self.rebound |= pat.ident == self.name;
            visit::visit_pat_ident(self, pat);
        }
        fn visit_expr_path(&mut self, path: &'a syn::ExprPath) {
            if path.path.is_ident(self.name) {
                self.refs += 1;
            }
            visit::visit_expr_path(self, path);
        }
        fn visit_expr_call(&mut self, call: &'a syn::ExprCall) {
            if self.nested == 0
                && matches!(strip(&call.func), Expr::Path(path) if path.path.is_ident(self.name))
            {
                self.calls += 1;
            }
            visit::visit_expr_call(self, call);
        }
        fn visit_expr_closure(&mut self, closure: &'a syn::ExprClosure) {
            self.nested += 1;
            visit::visit_expr_closure(self, closure);
            self.nested -= 1;
        }
        fn visit_expr_async(&mut self, block: &'a syn::ExprAsync) {
            self.nested += 1;
            visit::visit_expr_async(self, block);
            self.nested -= 1;
        }
    }
    item.sig.inputs.iter().enumerate().find_map(|(index, arg)| {
        let syn::FnArg::Typed(arg) = arg else {
            return None;
        };
        let Pat::Ident(parameter) = arg.pat.as_ref() else {
            return None;
        };
        let name = parameter.ident.to_string();
        let count = || Uses {
            name: &name,
            refs: 0,
            calls: 0,
            nested: 0,
            rebound: false,
        };
        let mut total = count();
        total.visit_block(&item.block);
        if total.refs != 1 || total.rebound {
            return None;
        }
        match worker {
            // The worker is the callback itself, as in commands::blocking.
            Expr::Path(p) if p.path.is_ident(&name) => Some(index),
            // Or the worker invokes the callback exactly once, as in the log
            // export picker. It cannot instead return, store, or defer it.
            Expr::Closure(closure) if closure.asyncness.is_none() => {
                let mut inner = count();
                inner.visit_expr(&closure.body);
                (inner.refs == 1 && inner.calls == 1 && !inner.rebound).then_some(index)
            }
            _ => None,
        }
    })
}

// Existing backend calls which reach SQLite or OS. Raw database checks
// are independent of these names; no concrete DB implementation is required.
const BLOCKING_METHODS: &[&str] = &[
    "get_settings",
    "save_setting",
    "ui_prefs_get",
    "ui_prefs_set",
    "theme_settings",
    "window_size_inputs",
    "flush_window_size",
    "get_cached_updates",
    "get_update_rules",
    "set_app_skip_version",
    "set_app_frozen",
    "set_app_hidden",
    "list_custom_apps",
    "delete_custom_app",
    "collect_local_app",
    "revert_collected_to_draft",
    "withdraw_submitted",
    "mark_submitted",
    "get_custom_app_pr_url",
    "get_custom_app_pr_payload",
    "get_starred_feed_cache",
    "save_starred_feed_cache",
    "get_search_list_cache",
    "save_search_list_cache",
    "get_favorites",
    "get_favorite_entries",
    "add_favorite",
    "toggle_favorite",
    "record_search_query",
    "get_search_history",
    "clear_search_history",
    "remove_search_query",
    "record_app_view",
    "watch_app",
    "unwatch_app",
    "get_watched_apps",
    "get_watch_notifications",
    "dismiss_watch_notification",
    "get_dismissed_watch_notifications",
    "restore_watch_notification",
    "import_user_data",
    "export_raw_backup_to",
    "show_file_in_folder",
    "open_folder",
    "open_leftover_directory",
    "uninstall_history_page",
    "preview_single_file",
    "unmanage_app",
    "switch_mirror",
    "save_interest_seeds",
    "clear_feed_feedback",
    "get_affinity_profile_summary",
    "list_custom_scan_dirs",
    "save_custom_scan_dirs",
    "open_url",
    "list_host_quotas",
];

const RAW_DB_METHODS: &[&str] = &[
    "db",
    "read_db",
    "write_db",
    "lock_db",
    "open_db",
    "exec_read",
    "exec_write",
    "with_immediate_transaction",
    "with_immediate_app_transaction",
];

// Each allowance permits at most one existing call in that exact function.
const GPUI_12_DEBT: &[(&str, &str, &str)] = &[
    (GPUI_THEME, "read_db_settings", "theme_settings"),
    (
        GPUI_WINDOW,
        "compute_main_window_options",
        "window_size_inputs",
    ),
];

fn lifecycle_exception(file: &str, owner: &str, call: &str) -> bool {
    GPUI_12_DEBT.contains(&(file, owner, call))
        || matches!(
            (file, owner, call),
            // Required initial state before starting the ordinary UI loop.
            (TAURI_MAIN, "run", "tauri::async_runtime::block_on")
        | (TAURI_WINDOW, "apply_startup_size", "window_size_inputs")
        | (GPUI_RUNTIME, "bootstrap_core", "block_on")
        | (GPUI_MAIN, "main", "initial_locale_from_settings")
        | (GPUI_MAIN, "initial_locale_from_settings", "get_settings")
        // Explicit teardown flushes, not a resize or UI command.
        | (TAURI_MAIN, "run", "flush_window_size")
        | (GPUI_MAIN, "main", "flush_window_size")
        )
}

#[derive(Default)]
struct Scope {
    aliases: Aliases,
    local: BTreeSet<String>,
    runtimes: BTreeSet<String>,
}

fn collect_item_binding(item: &Item, scope: &mut Scope) {
    match item {
        Item::Use(u) => record_import(&u.tree, &mut Vec::new(), &mut scope.aliases),
        Item::Fn(f) => {
            scope.local.insert(f.sig.ident.to_string());
        }
        Item::Mod(m) => {
            scope.local.insert(m.ident.to_string());
        }
        _ => {}
    }
}

struct Guard<'a> {
    file: &'a str,
    owner: String,
    scopes: Vec<Scope>,
    worker_wrappers: BTreeMap<String, usize>,
    command: bool,
    worker: bool,
    ui_callback: bool,
    shared_bridge: bool,
    allowed_seen: BTreeSet<(String, String)>,
    errors: Vec<String>,
}

impl<'a> Guard<'a> {
    fn new(file: &'a str, ast: &syn::File) -> Self {
        let worker_wrappers = ast
            .items
            .iter()
            .filter_map(|item| {
                let Item::Fn(f) = item else { return None };
                if !production(&f.attrs) {
                    return None;
                }
                worker_parameter(f).map(|position| (f.sig.ident.to_string(), position))
            })
            .collect();
        Self {
            file,
            worker_wrappers,
            owner: "<module>".into(),
            scopes: vec![Scope::default()],
            command: false,
            worker: false,
            ui_callback: false,
            shared_bridge: false,
            allowed_seen: BTreeSet::new(),
            errors: Vec::new(),
        }
    }

    fn error(&mut self, why: &str, call: &str) {
        self.errors
            .push(format!("{}::{}: {why}: {call}", self.file, self.owner));
    }

    fn hot(&self) -> bool {
        self.command
            || self.worker_wrappers.contains_key(&self.owner)
            || matches!(
                self.file,
                COMMANDS
                    | TAURI_WINDOW
                    | TAURI_MAIN
                    | GPUI_MAIN
                    | GPUI_RUNTIME
                    | GPUI_THEME
                    | GPUI_WINDOW
            )
    }

    fn scope(&mut self) -> &mut Scope {
        self.scopes.last_mut().unwrap()
    }

    fn shadowed(&self, symbol: &str) -> bool {
        self.scopes
            .iter()
            .rev()
            .any(|s| s.local.contains(symbol) || s.aliases.contains_key(symbol))
    }

    fn resolve(&self, path: Vec<String>) -> Vec<String> {
        let Some(head) = path.first() else {
            return path;
        };
        for scope in self.scopes.iter().rev() {
            if scope.local.contains(head) {
                return path;
            }
            if let Some(alias) = scope.aliases.get(head) {
                return alias.iter().chain(path.iter().skip(1)).cloned().collect();
            }
        }
        path
    }

    fn runtime_receiver(&self, e: &Expr) -> bool {
        match strip(e) {
            Expr::Path(p) if p.path.segments.len() == 1 => {
                let name = p.path.segments[0].ident.to_string();
                self.scopes
                    .iter()
                    .rev()
                    .find_map(|scope| {
                        if scope.runtimes.contains(&name) {
                            Some(true)
                        } else if scope.local.contains(&name) {
                            Some(false)
                        } else {
                            None
                        }
                    })
                    .unwrap_or(false)
            }
            Expr::MethodCall(m)
                if matches!(m.method.to_string().as_str(), "inner" | "as_ref" | "clone") =>
            {
                self.runtime_receiver(&m.receiver)
            }
            Expr::Call(c)
                if expr_segments(&c.func).is_some_and(|p| {
                    matches!(
                        names(&p).as_slice(),
                        ["Arc", "clone"] | ["std", "sync", "Arc", "clone"]
                    )
                }) =>
            {
                c.args.first().is_some_and(|a| self.runtime_receiver(a))
            }
            Expr::Unary(u) if matches!(u.op, syn::UnOp::Deref(_)) => self.runtime_receiver(&u.expr),
            Expr::Reference(r) => self.runtime_receiver(&r.expr),
            _ => false,
        }
    }

    fn check_blocking(&mut self, name: &str) {
        if !self.hot() || self.worker {
            return;
        }
        if !self.ui_callback
            && lifecycle_exception(self.file, &self.owner, name)
            && self
                .allowed_seen
                .insert((self.owner.clone(), name.to_string()))
        {
            return;
        }
        self.error("synchronous shell I/O must use a blocking worker", name);
    }

    fn check_services_ref(&mut self, path: &[String]) {
        if self.file != COMMANDS {
            return;
        }
        let resolved = self.resolve(path.to_vec());
        if let ["yezi_core", "services", rest @ ..] | ["services", rest @ ..] =
            names(&resolved).as_slice()
        {
            let Some(last) = rest.last() else { return };
            // Pure projections of an existing error into the IPC reply DTO.
            let error_projection = rest.len() == 1
                && matches!(
                    (self.owner.as_str(), *last),
                    ("installer_receipt", "package_command_report")
                        | (
                            "install_failure_payload",
                            "cancellation_stage" | "user_error_detail"
                        )
                );
            if !error_projection && last.starts_with(|c: char| c.is_ascii_lowercase()) {
                self.error(
                    "call CoreRuntime facades instead of services functions",
                    &resolved.join("::"),
                );
            }
        }
    }

    fn visit_function(&mut self, sig: &syn::Signature, code: &syn::Block, command: bool) {
        fn runtime_type(ty: &syn::Type) -> bool {
            match ty {
                syn::Type::Reference(r) => runtime_type(&r.elem),
                syn::Type::Path(p) => p.path.segments.last().is_some_and(|seg| {
                    matches!(seg.ident.to_string().as_str(), "Rt" | "CoreRuntime")
                        || matches!(&seg.arguments, syn::PathArguments::AngleBracketed(args)
                            if args.args.iter().any(|arg| matches!(arg,
                                syn::GenericArgument::Type(ty) if runtime_type(ty))))
                }),
                _ => false,
            }
        }
        let owner = std::mem::replace(&mut self.owner, sig.ident.to_string());
        let saved_command = self.command;
        self.command |= command;
        let worker = std::mem::replace(&mut self.worker, false);
        self.scopes.push(Scope::default());
        for arg in &sig.inputs {
            if let syn::FnArg::Typed(arg) = arg {
                let ids = bindings(&arg.pat);
                if runtime_type(&arg.ty) {
                    self.scope().runtimes.extend(ids.iter().cloned());
                }
                self.scope().local.extend(ids);
            }
        }
        self.visit_block(code);
        self.scopes.pop();
        self.owner = owner;
        self.command = saved_command;
        self.worker = worker;
    }
}

impl<'ast> Visit<'ast> for Guard<'_> {
    fn visit_item(&mut self, node: &'ast Item) {
        if production(item_attrs(node)) {
            visit::visit_item(self, node);
        }
    }

    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if let Some((_, items)) = &module.content {
            self.scopes.push(Scope::default());
            for item in items.iter().filter(|i| production(item_attrs(i))) {
                collect_item_binding(item, self.scope());
            }
            for item in items {
                self.visit_item(item);
            }
            self.scopes.pop();
        }
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        let command = node
            .attrs
            .iter()
            .any(|attr| names(&self.resolve(segments(attr.path()))) == ["tauri", "command"]);
        self.visit_function(&node.sig, &node.block, command);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        if production(&node.attrs) {
            self.visit_function(&node.sig, &node.block, false);
        }
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        self.scopes.push(Scope::default());
        for stmt in &block.stmts {
            if let Stmt::Item(item) = stmt {
                if production(item_attrs(item)) {
                    collect_item_binding(item, self.scope());
                }
            }
        }
        for stmt in &block.stmts {
            self.visit_stmt(stmt);
        }
        self.scopes.pop();
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        if production(&local.attrs) {
            visit::visit_local(self, local);
            let ids = bindings(&local.pat);
            let is_runtime = local
                .init
                .as_ref()
                .is_some_and(|i| self.runtime_receiver(&i.expr));
            for id in &ids {
                self.scope().runtimes.remove(id);
            }
            if is_runtime {
                self.scope().runtimes.extend(ids.iter().cloned());
            }
            self.scope().local.extend(ids);
        }
    }

    fn visit_expr_block(&mut self, block: &'ast syn::ExprBlock) {
        if production(&block.attrs) {
            visit::visit_expr_block(self, block);
        }
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        if production(&closure.attrs) {
            self.scopes.push(Scope::default());
            self.scope()
                .local
                .extend(closure.inputs.iter().flat_map(bindings));
            let saved = self.worker;
            self.worker &= closure.asyncness.is_none();
            visit::visit_expr_closure(self, closure);
            self.worker = saved;
            self.scopes.pop();
        }
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        if production(&arm.attrs) {
            self.scopes.push(Scope::default());
            self.scope().local.extend(bindings(&arm.pat));
            visit::visit_arm(self, arm);
            self.scopes.pop();
        }
    }

    fn visit_expr_async(&mut self, block: &'ast syn::ExprAsync) {
        // Constructing a Future on a blocking worker is not executing it there.
        if production(&block.attrs) {
            let saved = std::mem::replace(&mut self.worker, false);
            visit::visit_expr_async(self, block);
            self.worker = saved;
        }
    }

    fn visit_expr_path(&mut self, path: &'ast syn::ExprPath) {
        if production(&path.attrs) {
            self.check_services_ref(&segments(&path.path));
            visit::visit_expr_path(self, path);
        }
    }

    fn visit_expr_field(&mut self, field: &'ast syn::ExprField) {
        if !production(&field.attrs) {
            return;
        }
        if let syn::Member::Named(name) = &field.member {
            if name == "state" && self.file == COMMANDS && self.runtime_receiver(&field.base) {
                self.error("direct CoreRuntime.state access outside facades", "state");
            }
            if name == "db"
                && matches!(strip(&field.base), Expr::Field(f)
                if matches!(&f.member, syn::Member::Named(name) if name == "state"))
            {
                self.error("raw database access in shell code", "state.db");
            }
        }
        visit::visit_expr_field(self, field);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if !production(&call.attrs) {
            return;
        }
        let path = expr_segments(&call.func)
            .map(|p| self.resolve(p))
            .unwrap_or_default();
        let n = names(&path);
        if n == ["yezi_core", "event_stream", "CoreEventStream", "new"]
            && BRIDGES.contains(&(self.file, self.owner.as_str()))
        {
            self.shared_bridge = true;
        }
        if matches!(
            n.as_slice(),
            ["yezi_core", "db", "Database", ..] | ["rusqlite", "Connection", ..]
        ) {
            self.error("raw database access in shell code", &path.join("::"));
        }
        let io = match n.as_slice() {
            ["std", "process", "Command", "new"]
                if self.file == GPUI_RUNTIME && self.owner == "show_fatal_startup_error" =>
            {
                // Explicit fatal-error dialog, not an approved general OS path.
                !matches!(call.args.first(), Some(Expr::Lit(syn::ExprLit {lit: syn::Lit::Str(s), ..}))
                    if matches!(s.value().as_str(), "osascript" | "zenity" | "kdialog"))
            }
            ["std", "fs", ..]
            | ["std", "net", "TcpListener" | "TcpStream" | "UdpSocket", ..]
            | ["std", "process", "Command", ..]
            | ["rfd", "FileDialog", ..]
            | ["open", ..]
            | ["reqwest", "blocking", ..]
            | ["tauri", "async_runtime", "block_on"]
            | ["initial_locale_from_settings"] => true,
            _ => false,
        };
        if io {
            self.check_blocking(&path.join("::"));
        }
        let worker_arg = if direct_worker(&path) {
            Some(0)
        } else if let [name] = n.as_slice() {
            self.worker_wrappers
                .get(*name)
                .copied()
                .filter(|_| !self.shadowed(name))
        } else {
            None
        };
        self.visit_expr(&call.func);
        for (i, arg) in call.args.iter().enumerate() {
            // Argument expressions are evaluated before dispatch to the worker.
            let saved = self.worker;
            if Some(i) == worker_arg
                && matches!(strip(arg), Expr::Closure(c) if c.asyncness.is_none())
            {
                self.worker = true;
            }
            self.visit_expr(arg);
            self.worker = saved;
        }
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        if !production(&node.attrs) {
            return;
        }
        let method = node.method.to_string();
        if RAW_DB_METHODS.contains(&method.as_str()) {
            self.error("raw database access in shell code", &method);
        }
        // GPUI Context::subscribe takes arguments. A naked hub subscription
        // takes none; consider both methods, even if the stream also exists.
        if node.args.is_empty()
            && matches!(method.as_str(), "subscribe" | "subscribe_with_marks")
            && (BRIDGES.iter().any(|(path, _)| *path == self.file)
                || matches!(strip(&node.receiver), Expr::Field(f)
                    if matches!(&f.member, syn::Member::Named(name) if name == "events")))
        {
            self.error(
                "use CoreEventStream instead of subscribing to the raw event hub",
                &method,
            );
        }
        if BLOCKING_METHODS.contains(&method.as_str())
            || matches!(
                method.as_str(),
                "exists"
                    | "try_exists"
                    | "is_file"
                    | "is_dir"
                    | "canonicalize"
                    | "symlink_metadata"
                    | "metadata"
                    | "read_dir"
                    | "block_on"
            )
        {
            self.check_blocking(&method);
        }
        self.visit_expr(&node.receiver);
        for arg in &node.args {
            let was_ui = self.ui_callback;
            self.ui_callback |= self.file == GPUI_MAIN && method == "run";
            self.visit_expr(arg);
            self.ui_callback = was_ui;
        }
    }
}

fn inspect<'a>(file: &'a str, ast: &syn::File) -> Guard<'a> {
    let mut guard = Guard::new(file, ast);
    if production(&ast.attrs) {
        for item in ast.items.iter().filter(|it| production(item_attrs(it))) {
            // Local functions/variables still shadow an approved root wrapper.
            if matches!(item, Item::Fn(f) if guard.worker_wrappers.contains_key(f.sig.ident.to_string().as_str()))
            {
                continue;
            }
            collect_item_binding(item, guard.scope());
        }
        guard.visit_file(ast);
    }
    guard
}

fn assert_clean(errors: &[String]) {
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

fn read_entry(file: &str) -> syn::File {
    let path = super::workspace_root().join(file);
    let source =
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    syn::parse_file(&source).unwrap_or_else(|err| panic!("{file}: {err}"))
}

#[test]
fn tauri_commands_route_exclusively_through_core_facades() {
    assert_clean(&inspect(COMMANDS, &read_entry(COMMANDS)).errors);
}

#[test]
fn shells_use_core_event_stream_for_primary_event_bridge() {
    for &(file, primary) in BRIDGES {
        let bridge = inspect(file, &read_entry(file));
        assert!(
            bridge.shared_bridge,
            "{file}::{primary} must construct CoreEventStream in production"
        );
        assert_clean(&bridge.errors);
    }
}

#[test]
fn shells_keep_raw_database_and_blocking_io_off_foreground_paths() {
    let files = read_modules(&super::workspace_root());
    let guards = files
        .iter()
        .map(|(file, ast)| inspect(file, ast))
        .collect::<Vec<_>>();
    for &(file, function, api) in GPUI_12_DEBT {
        assert!(
            guards
                .iter()
                .any(|g| g.file == file && g.allowed_seen.contains(&(function.into(), api.into()))),
            "remove the spent #12 exception for {file}::{function} -> {api}"
        );
    }
    assert_clean(
        &guards
            .into_iter()
            .flat_map(|g| g.errors)
            .collect::<Vec<_>>(),
    );
}

fn snippet(file: &str, source: &str) -> Vec<String> {
    inspect(file, &syn::parse_file(source).unwrap()).errors
}

#[test]
fn shell_guard_rejects_split_db_access_and_aliased_service_bypass_but_keeps_dtos() {
    let source = r##"
        use yezi_core::services::{self as api, get_settings as unwrapped, UninstallHistory};
        use yezi_core::AppError;
        type Response = Result<UninstallHistory, AppError>;
        fn allowed(frame: Frame) {
            let _ = frame.state;
            let _: Option<api::UninstallHistory> = None;
            let _ = r#"services::get_settings(&rt.state); std::fs::metadata()"#;
        }
        #[tauri :: command]
        fn bad(rt: Rt<'_>) {
            // Lines, spacing, and alias do not change the call.
            let runtime = Arc::clone(rt.inner());
            let _ = &runtime
                . state;
            let _ = runtime . state
                . db ();
            let _ = api :: get_settings (&runtime.state);
            let callback = unwrapped;
            let _ = callback(&runtime.state);
        }
    "##;
    let errors = snippet(COMMANDS, source);
    assert!(errors.iter().all(|e| e.contains("::bad:")), "{errors:?}");
    for entry in [
        "outside facades: state",
        "raw database",
        "services::get_settings",
    ] {
        assert!(
            errors.iter().any(|e| e.contains(entry)),
            "{entry}: {errors:?}"
        );
    }
}

#[test]
fn shell_guard_requires_true_worker_and_only_gives_it_the_closure_body() {
    let source = r#"
        async fn blocking<R, F>(f: F) -> AppResult<R> {
            tokio::task::spawn_blocking(f).await.map_err(|e| AppError::new(e.to_string()))?
        }
        use std::{fs as disk};
        use tokio::task::spawn_blocking as dispatch;
        #[tauri::command]
        async fn legal(rt: Rt<'_>) {
            let _ = rt.paths.log_dir.clone();
            blocking(move || rt.settings().get_settings()).await;
            dispatch(move || disk::metadata("owned")).await;
        }
        #[tauri::command(rename_all = "snake_case")]
        async fn bent(rt: Rt<'_>) {
            let blocking = |callback: fn()| callback();
            blocking(|| { let _ = disk
                :: metadata("fixture"); });
            dispatch({
                let _ = std::fs::metadata("fixture");
                move || ()
            }).await;
            dispatch(|| async { let _ = disk::metadata("fixture"); }).await;
            let _ = rt.settings().get_settings();
        }
    "#;
    let errors = snippet(COMMANDS, source);
    assert_eq!(errors.len(), 4, "{errors:?}");
    assert!(errors.iter().all(|e| e.contains("::bent:")), "{errors:?}");
    let false_wrapper = r#"
        async fn blocking<F>(f: F) { tokio::task::spawn_blocking(|| ()).await; f(); }
        #[tauri::command]
        async fn never_isolated() {
            blocking(|| std::fs::metadata("fixture")).await;
        }
    "#;
    assert_eq!(snippet(COMMANDS, false_wrapper).len(), 1);
}

#[test]
fn shell_guard_proves_delegated_picker_argument_cannot_escape_the_worker() {
    let source = r#"
        #[tauri::command]
        async fn export() {
            export_bundle(path, |dir| rfd::FileDialog::new().set_directory(dir).save_file()).await;
        }
        async fn export_bundle(path: PathBuf, choose: impl FnOnce(&Path) -> Option<PathBuf>) -> AppResult<()> {
            tokio::task::spawn_blocking(move || {
                std::fs::create_dir_all(&path)?;
                let _ = choose(&path);
                Ok(())
            }).await.map_err(map_error)?
        }
    "#;
    assert_clean(&snippet("apps/tauri/src-tauri/src/z_log.rs", source));
    let after_join = source.replace(
        "map_err(map_error)",
        "map_err(|e| { let _ = std::fs::metadata(path); map_error(e) })",
    );
    let post_errors = snippet("apps/tauri/src-tauri/src/z_log.rs", &after_join);
    assert_eq!(post_errors.len(), 1, "{post_errors:?}");
    assert!(
        post_errors[0].contains("::export_bundle:") && post_errors[0].contains("std::fs::metadata")
    );
    for (original, changed) in [
        ("let _ = choose(&path);", "let _ = || choose(&path);"),
        ("Ok(())", "Ok(choose)"),
        ("tokio::task::spawn_blocking", "tokio::task::spawn"),
    ] {
        let altered = source.replace(original, changed);
        assert!(
            snippet("apps/tauri/src-tauri/src/z_log.rs", &altered)
                .iter()
                .any(|e| e.contains("rfd::FileDialog::new")),
            "{changed}"
        );
    }
}

#[test]
fn shell_guard_only_skips_test_items_and_checks_nested_production_and_other_platforms() {
    let source = r#"
        #[cfg(all(test, windows))]
        mod fixtures {
            mod nested { fn allowed() { rt.state.db(); } }
        }
        #[cfg(any(test, windows))]
        mod production {
            fn rejected() { core.state.db(); }
        }
        #[cfg(not(test))]
        fn also_rejected() { core.state.db(); }
    "#;
    let errors = snippet(GPUI_RUNTIME, source);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors.iter().all(|e| e.contains("rejected")), "{errors:?}");
}

#[test]
fn shell_guard_requires_real_primary_stream_and_rejects_either_raw_subscription() {
    let clean = syn::parse_file(
        r#"
        use yezi_core::event_stream::{CoreEventStream as Stream};
        fn spawn_core_event_pump() {
            let _ = Stream :: new(core);
            ctx.subscribe(&entity, on_change);
        }
        #[cfg(test)]
        mod fixtures { mod nested { fn raw() { core.events.subscribe(); } } }
    "#,
    )
    .unwrap();
    let yes = inspect(GPUI_RUNTIME, &clean);
    assert!(yes.shared_bridge);
    assert_clean(&yes.errors);
    let wrong = syn::parse_file(
        r#"
        use yezi_core::event_stream::CoreEventStream;
        fn unrelated() { let _ = CoreEventStream::new(core); }
        fn spawn_core_event_pump() {
            let _ = runtime . events . subscribe ();
            let _ = runtime . events . subscribe_with_marks ();
        }
    "#,
    )
    .unwrap();
    let no = inspect(GPUI_RUNTIME, &wrong);
    assert!(!no.shared_bridge && no.errors.len() == 2, "{:?}", no.errors);
    let masked = syn::parse_file(
        r#"
        use yezi_core::event_stream::CoreEventStream;
        fn spawn_core_event_pump() {
            let _ = CoreEventStream::new(runtime);
            let _ = runtime.events.subscribe();
        }
    "#,
    )
    .unwrap();
    let both = inspect(GPUI_RUNTIME, &masked);
    assert!(
        both.shared_bridge && both.errors.len() == 1,
        "{:?}",
        both.errors
    );
}

#[test]
fn shell_guard_bounds_known_gpui_startup_debt_to_one_specific_method_per_site() {
    let matching = "fn read_db_settings() { global.core.settings().theme_settings(); }";
    assert_clean(&snippet(GPUI_THEME, matching));
    let duplicate = "fn read_db_settings() { core.settings().theme_settings(); core.settings().theme_settings(); }";
    assert_eq!(snippet(GPUI_THEME, duplicate).len(), 1);
    assert_eq!(snippet(GPUI_WINDOW, matching).len(), 1);
    let moved = "fn paint() { core.settings().theme_settings(); }";
    assert_eq!(snippet(GPUI_THEME, moved).len(), 1);
    let preloop = "fn main() { initial_locale_from_settings(&core); app.run(move |ctx| {}); }";
    assert_clean(&snippet(GPUI_MAIN, preloop));
    let foreground = "fn main() { app.run(move |ctx| { initial_locale_from_settings(&core); }); }";
    assert_eq!(snippet(GPUI_MAIN, foreground).len(), 1);
}
