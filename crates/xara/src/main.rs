//! The `skipwave` command: the modem itself is the library's `daemon`, which the apps embed.

fn main() -> std::process::ExitCode {
    xara::daemon::main()
}
