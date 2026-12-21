//! System Vitals administrator helper. Started by the app through the Windows administrator
//! prompt for one approved action; it checks the request itself, does that one thing, sends
//! the answer back through the app's pipe and exits. See docs/elevation-plan.md.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Ok((request, pipe)) = system_vitals_lib::admin::Request::from_args(&args) else {
        // Nothing is done for a request it does not recognise.
        std::process::exit(2);
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let answer = system_vitals_lib::admin::perform(&request, now);
    let ok = answer.ok;
    #[cfg(windows)]
    if system_vitals_lib::admin::send_answer(&pipe, &answer).is_err() {
        std::process::exit(3);
    }
    #[cfg(not(windows))]
    let _ = pipe;
    std::process::exit(if ok { 0 } else { 1 });
}
