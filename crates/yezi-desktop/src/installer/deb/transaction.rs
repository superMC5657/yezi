//! Executed only after authorization, with dpkg's frontend lock held until verification.
use super::policy::*;

pub fn perform(
    sys: &dyn System,
    arguments: &[String],
    apply: impl FnOnce(&str, bool) -> Result<bool, i32>,
) -> Result<(), i32> {
    let [action, pkg, version, path_hash, proof, deadline] = arguments else {
        return Err(STALE);
    };
    let purge = match action.as_str() {
        "remove" => false,
        "purge" => true,
        _ => return Err(STALE),
    };
    let until = deadline.parse::<u64>().map_err(|_| STALE)?;
    let fresh = || (now()..=now() + EXPIRY).contains(&until);
    let digest = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    if !fresh() || !valid(pkg, version) || !digest(path_hash) || !digest(proof) {
        return Err(STALE);
    }
    // The caller cannot choose a path to read as root. Recover it from the exact package list.
    let list = sys.query(QUERY, &["-L", "--", pkg]).map_err(|_| STALE)?;
    let path = list.lines().find(|s| hash(s) == *path_hash).ok_or(STALE)?;
    let (plan, _) = inspect(sys, path, purge).map_err(|_| STALE)?;
    if plan.package.id != *pkg
        || plan.package.version != *version
        || plan.proof != *proof
        || !fresh()
    {
        return Err(STALE);
    }
    // Only a pre-spawn error can skip readback. A child might have changed the
    // package database before failing, even when the intended final state was reached.
    let clean_exit = apply(pkg, purge)?;
    let verified = verify(sys, pkg, purge).is_ok();
    if clean_exit && verified {
        Ok(())
    } else {
        Err(PARTIAL)
    }
}
