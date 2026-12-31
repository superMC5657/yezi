/// 全局状态只允许初始化一次。父进程确认确实运行了指定用例，子进程执行断言。
pub fn rerun_in_fresh_process(test: &str) -> bool {
    const CHILD: &str = "YEZI_ISOLATED_TEST_NAME";
    if std::env::var_os(CHILD).as_deref() == Some(std::ffi::OsStr::new(test)) {
        return false;
    }
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, test)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success() && stdout.contains("1 passed"),
        "{test}: {stdout}{}",
        String::from_utf8_lossy(&result.stderr)
    );
    true
}
