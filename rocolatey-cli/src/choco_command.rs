use rocolatey_lib::println_verbose;

pub fn choco_args(verb: &str, pre: bool, limitoutput: bool) -> Vec<&str> {
    let mut args = vec![verb, "--ignore-http-cache", "-y"];
    if pre {
        args.push("--pre");
    }
    if limitoutput {
        args.push("-r");
    }
    if rocolatey_lib::is_verbose_mode() {
        args.push("-v");
    }
    args
}

/// Dispatch a mutating Chocolatey command (locally or via the configured server)
/// and exit with its exit code.
pub async fn run_choco_and_exit(
    verb: &str,
    packages: &[&str],
    pre: bool,
    limitoutput: bool,
    success: impl FnOnce(&str) -> String,
    failure: impl FnOnce(&str, i32) -> String,
) {
    let args = choco_args(verb, pre, limitoutput);
    let exit_code = rocolatey_lib::run_choco(&args, packages).await;
    let names = packages.join(", ");

    if exit_code == 0 {
        println_verbose(&success(&names));
    } else {
        println_verbose(&failure(&names, exit_code));
    }
    std::process::exit(exit_code);
}
