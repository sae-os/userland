//! Clang driver defaults for the installed SaeOS C SDK.

use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};

fn clang(original: Vec<std::ffi::OsString>) -> Command {
    let mut args = vec![
        "--target=x86_64-unknown-linux-gnu",
        "-nostdinc",
        "-isystem",
        "/usr/include",
        "-isystem",
        "/usr/lib/clang/23/include",
        "-U__linux__",
        "-U__linux",
        "-Ulinux",
        "-D__saeos__",
        "-fno-stack-protector",
    ];
    let static_link = original.iter().any(|arg| arg == "-static");
    let shared = original.iter().any(|arg| arg == "-shared");
    if static_link {
        args.extend(["-fno-pie", "-ftls-model=local-exec"]);
    } else {
        args.extend(["-fPIC", "-D__SAEOS_DYNAMIC__"]);
    }
    let mut link = !original.is_empty();
    for arg in &original {
        let Some(arg) = arg.to_str() else { continue };
        if matches!(
            arg,
            "-c" | "-S" | "-E" | "-M" | "-MM" | "-fsyntax-only" | "--version" | "--help" | "-###"
        ) || arg.starts_with("-dump")
            || arg.starts_with("-print-")
        {
            link = false;
        }
    }
    if link {
        args.extend(["-nostdlib", "--ld-path=/bin/ld.lld", "-L/usr/lib"]);
        if static_link {
            args.extend([
                "-Wl,-T,/usr/lib/saeos/user.ld,--no-pie,--gc-sections",
                "/usr/lib/crt1.o",
            ]);
        } else {
            args.extend([
                "-Wl,--threads=1,-z,now,-z,relro,--hash-style=both",
                "/usr/lib/crt-dso.o",
            ]);
            if !shared {
                args.extend([
                    "-pie",
                    "-Wl,--dynamic-linker=/lib/ld-saeos-x86_64.so.1",
                    "/usr/lib/Scrt1.o",
                ]);
            }
        }
    }
    let mut command = Command::new("/bin/clang");
    command.args(args).args(original);
    if link {
        command.args([
            "-x",
            "none",
            "-Wl,--start-group",
            if static_link {
                "/usr/lib/libc.a"
            } else {
                "-lc"
            },
            "/usr/lib/saeos/libclang_rt.builtins.a",
            "-Wl,--end-group",
        ]);
    }
    command
}

fn main() -> ExitCode {
    let error = clang(std::env::args_os().skip(1).collect()).exec();
    eprintln!("cc: /bin/clang: {error}");
    ExitCode::from(127)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(args: &[&str]) -> Vec<String> {
        let cmd = clang(args.iter().map(Into::into).collect());
        assert_eq!(cmd.get_program(), "/bin/clang");
        cmd.get_args()
            .map(|s| s.to_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn compile_only_keeps_arguments_and_omits_linker_inputs() {
        let args = flags(&["-c", "two words.c", "-o", "result.o"]);
        assert!(args.ends_with(&[
            "-c".into(),
            "two words.c".into(),
            "-o".into(),
            "result.o".into()
        ]));
        assert!(!args.iter().any(|a| a == "-nostdlib"));
    }

    #[test]
    fn startup_objects_match_link_mode() {
        for (args, startup, libc) in [
            (vec!["a.o"], Some("/usr/lib/Scrt1.o"), "-lc"),
            (
                vec!["-static", "a.o"],
                Some("/usr/lib/crt1.o"),
                "/usr/lib/libc.a",
            ),
            (vec!["-shared", "a.o"], None, "-lc"),
        ] {
            let flags = flags(&args);
            let input = flags.iter().position(|a| a == "a.o").unwrap();
            assert_eq!(
                flags[..input]
                    .iter()
                    .find(|a| a.ends_with("crt1.o"))
                    .map(String::as_str),
                startup
            );
            assert!(flags[input + 1..].iter().any(|a| a == libc));
        }
    }
}
