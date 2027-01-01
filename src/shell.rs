pub const BASH_EXECUTABLE: &str = "/usr/bin/bash";
pub const BASH_SYSTEM_STARTUP_FILE: &str = "/etc/bash.bashrc";
pub const BASH_USER_STARTUP_FILE: &str = "~/.bashrc";
pub const BASH_SCRIPT_EXTENSION: &str = ".sh";
pub const TARGET_ARCHITECTURE: &str = "x86_64-unknown-none";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EnvironmentVariable<'a> {
    pub name: &'a str,
    pub value: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BashInvocation<'a> {
    pub executable: &'a str,
    pub arguments: &'a [&'a str],
    pub environment: &'a [EnvironmentVariable<'a>],
    pub working_directory: &'a str,
    pub stdin: &'a [u8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BashError {
    RuntimeUnavailable,
}

impl BashError {
    pub const fn message(self) -> &'static str {
        match self {
            Self::RuntimeUnavailable => {
                "Bash cannot run: the kernel has no userspace process or syscall runtime."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BashOutput {
    pub exit_code: i32,
    pub stdout_len: usize,
    pub stderr_len: usize,
}

pub trait BashExecutor {
    fn execute(
        &mut self,
        invocation: BashInvocation<'_>,
        stdout: &mut [u8],
        stderr: &mut [u8],
    ) -> Result<BashOutput, BashError>;
}

pub struct BashRuntime;

impl BashRuntime {
    pub const fn new() -> Self {
        Self
    }
}

impl Default for BashRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl BashExecutor for BashRuntime {
    fn execute(
        &mut self,
        _invocation: BashInvocation<'_>,
        _stdout: &mut [u8],
        _stderr: &mut [u8],
    ) -> Result<BashOutput, BashError> {
        Err(BashError::RuntimeUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bash_runtime_reports_missing_process_and_syscall_support() {
        let args = ["-c", "printf nepOS"];
        let environment = [EnvironmentVariable {
            name: "LANG",
            value: "C",
        }];
        let invocation = BashInvocation {
            executable: BASH_EXECUTABLE,
            arguments: &args,
            environment: &environment,
            working_directory: "/",
            stdin: b"",
        };

        assert_eq!(
            BashRuntime::new().execute(invocation, &mut [], &mut []),
            Err(BashError::RuntimeUnavailable)
        );
        assert!(BashError::RuntimeUnavailable
            .message()
            .contains("syscall runtime"));
    }
}
