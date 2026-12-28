//! The clock all of mou uses: nanoseconds since the Mac started, not counting sleep.

use mou_core::types::{MS, Ns};

const CLOCK_UPTIME_RAW: u32 = 8;

pub fn now() -> Ns {
    // SAFETY: takes a constant and returns a number.
    unsafe { crate::ffi::clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }
}

/// Runs the current thread before others, as for everything the user feels directly. Returns whether macOS also
/// promised to run it in time while other programs use all processors. It must only do short work.
pub fn make_thread_interactive() -> bool {
    /// How long the thread works at a time, and when that has to be done.
    const WORK: Ns = MS;
    const DEADLINE: Ns = 2 * MS;
    let mut base = crate::ffi::Timebase::default();
    // SAFETY: writes two numbers.
    unsafe { crate::ffi::mach_timebase_info(&raw mut base) };
    let units = |t: Ns| (t * u64::from(base.denom) / u64::from(base.numer.max(1))) as u32;
    // Events do not come at regular times, so there is no period.
    let mut policy = libc::thread_time_constraint_policy {
        period: 0,
        computation: units(WORK),
        constraint: units(DEADLINE),
        preemptible: 1,
    };
    // SAFETY: changes only the calling thread, with a documented class and a valid relative priority, and with a
    // policy that has the type and size that belong to its number. The class stays if macOS refuses the policy.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
        libc::thread_policy_set(
            libc::pthread_mach_thread_np(libc::pthread_self()),
            libc::THREAD_TIME_CONSTRAINT_POLICY as libc::thread_policy_flavor_t,
            (&raw mut policy).cast(),
            libc::THREAD_TIME_CONSTRAINT_POLICY_COUNT,
        ) == 0
    }
}

/// Local date and time, in a form that sorts by time and can be a file name.
pub fn local_text() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let seconds = now.as_secs() as libc::time_t;
    // SAFETY: a zeroed `tm` is a valid output buffer, and both pointers are valid.
    let t = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&raw const seconds, &raw mut t);
        t
    };
    format!(
        "{:04}-{:02}-{:02} {:02}.{:02}.{:02}.{:03}",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min,
        t.tm_sec,
        now.subsec_millis()
    )
}

/// A time as people write it in the language of the interface, for example “Today at 18:30:05”.
pub fn friendly(stamp: &str, format: &str) -> Option<String> {
    use mou_core::text::{Lang, lang};
    use objc2_foundation::{NSDateFormatter, NSDateFormatterStyle as Style, NSLocale, NSString};
    let formatter = |locale: &str| {
        let f = NSDateFormatter::new();
        f.setLocale(Some(&NSLocale::localeWithLocaleIdentifier(&NSString::from_str(locale))));
        f
    };
    let read = formatter("en_US_POSIX");
    read.setDateFormat(Some(&NSString::from_str(format)));
    let date = read.dateFromString(&NSString::from_str(stamp))?;
    let part = |day: Style, time: Style| {
        let f = formatter(if lang() == Lang::Vietnamese { "vi_VN" } else { "en_GB" });
        f.setDateStyle(day);
        f.setTimeStyle(time);
        f.setDoesRelativeDateFormatting(true);
        f.stringFromDate(&date).to_string()
    };
    // macOS puts the time in front in Vietnamese, which reads badly in a list of days.
    Some(mou_core::tf!(
        "{} at {}",
        part(Style::MediumStyle, Style::NoStyle),
        part(Style::NoStyle, Style::MediumStyle)
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn macos_accepts_the_deadline() {
        assert!(std::thread::spawn(super::make_thread_interactive).join().unwrap());
    }
}
