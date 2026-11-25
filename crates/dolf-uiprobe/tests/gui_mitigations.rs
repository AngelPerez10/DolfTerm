//! The GUI mitigations are process-wide and permanent, so they are tested in their own test
//! binary: nothing else runs in this process with strict handle checks turned on.

use dolf_platform::harden_gui_process;
use dolf_uiprobe as ui_probe;

#[test]
fn harden_gui_process_enables_the_policies() {
    harden_gui_process().unwrap();
    // Idempotent: the same policies can be requested again.
    harden_gui_process().unwrap();
    let m = ui_probe::process_mitigations(std::process::id()).unwrap();
    assert!(m.no_remote_images, "{m:?}");
    assert!(m.no_low_mandatory_label_images, "{m:?}");
    assert!(m.prefer_system32_images, "{m:?}");
    assert!(m.strict_handle_checks, "{m:?}");
    assert!(m.extension_points_disabled, "{m:?}");
}
