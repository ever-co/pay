// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-cli`: the same program as `pay`, under its first name, kept for scripts that use it.

fn main() -> std::process::ExitCode {
    ever_pay_cli::run()
}
