//! Running a command with the rights of the system's administrator, which
//! asks the user for their password in the terminal it runs in.
//!
//! The OS seam for elevation (ADR 0017).

/// The program running what follows it as the administrator, for a shell
/// line that names it.
#[cfg(unix)]
pub const PROGRAM: &str = "sudo";
