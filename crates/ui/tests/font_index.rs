//! Index des polices de GPUI modifié (vendor/gpui) : voir font_index.rs.

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[test]
fn font_index_matches_a_full_scan() {
    gpui::font_index_self_test().unwrap();
}
