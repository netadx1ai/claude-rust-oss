fn main() {
    // Set BUILD_DATE at compile time so `--version` can display it.
    // Uses the `SOURCE_DATE_EPOCH` convention if set, otherwise current UTC date.
    let date = if let Ok(epoch) = std::env::var("SOURCE_DATE_EPOCH") {
        epoch
    } else {
        // Get current date from the `date` command to avoid a build dependency.
        std::process::Command::new("date")
            .args(["-u", "+%Y-%m-%d"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "unknown".to_string())
    };
    println!("cargo:rustc-env=BUILD_DATE={date}");
}
