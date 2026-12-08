use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use clearmap_lib::classifier::anchor::AnchorMap;
use clearmap_lib::classifier::l1_rules::{apply_l1_classification, load_and_merge_rules};
use clearmap_lib::classifier::l2_probe::{load_uninstall_index, probe_single_node_l2};
use clearmap_lib::models::SemanticSource;
use clearmap_lib::privilege::{is_process_elevated, list_fixed_drives_with_recycle};
use clearmap_lib::scanner::win32::Win32ParallelScanner;
use clearmap_lib::scanner::DiskScanner;
use clearmap_lib::store::viewport::build_semantic_viewport;

#[test]
#[ignore = "real machine C drive read-only benchmark"]
fn bench_real_c_drive_scan_and_coverage() {
    let elevated = is_process_elevated();
    let drives = list_fixed_drives_with_recycle();
    let c_drive = drives
        .iter()
        .find(|d| d.root_path.eq_ignore_ascii_case("C:\\"))
        .expect("C:\\ exists");

    println!(
        "Elevated={elevated}, C:\\ total={} MB, used={} MB, recycle={} MB, free={} MB",
        c_drive.total_bytes / (1024 * 1024),
        c_drive.used_bytes / (1024 * 1024),
        c_drive.recycle_bin_bytes / (1024 * 1024),
        c_drive.free_bytes / (1024 * 1024),
    );

    let start = Instant::now();
    let scanner = Win32ParallelScanner::default();
    let mut store = scanner
        .scan("C:\\", Arc::new(AtomicBool::new(false)), Box::new(|_| {}))
        .expect("scan C:\\");
    let scan_ms = start.elapsed().as_millis();

    let builtin = include_str!("../../rules/builtin_rules.json");
    let engine = load_and_merge_rules(builtin, None).unwrap();
    let anchors = AnchorMap::resolve_system_anchors();
    let l1_matched = apply_l1_classification(&mut store, &engine, &anchors);
    let reg = load_uninstall_index();

    let vp = build_semantic_viewport(&store, store.root_id());
    let mut top20_recognized = 0usize;
    println!("Scan finished in {scan_ms} ms, nodes={}, files={}, root_bytes={} MB",
        store.len(),
        store.node(store.root_id()).file_count,
        store.node(store.root_id()).total_disk_size / (1024 * 1024)
    );
    println!("L1 matched nodes={l1_matched}, viewport blocks={}", vp.blocks.len());

    let top20_ids: Vec<u32> = vp.blocks.iter().take(20).map(|b| b.node_id).collect();
    for id in &top20_ids {
        if store.node(*id).semantic.source == SemanticSource::Unclassified {
            let _ = probe_single_node_l2(&mut store, *id, &reg, &anchors);
        }
    }

    let vp_after = build_semantic_viewport(&store, store.root_id());
    for (idx, b) in vp_after.blocks.iter().take(20).enumerate() {
        let src = store.node(b.node_id).semantic.source;
        if src != SemanticSource::Unclassified {
            top20_recognized += 1;
        }
        println!(
            "Top {:02}: {:>8.2} MB | {:?} | {:?} | {} ({})",
            idx + 1,
            b.disk_size as f64 / (1024.0 * 1024.0),
            b.risk_level,
            src,
            b.display_name,
            store.full_path(b.node_id)
        );
    }

    let gap_pct = if c_drive.used_bytes > 0 {
        ((store.node(store.root_id()).total_disk_size as f64 - c_drive.used_bytes as f64).abs()
            / c_drive.used_bytes as f64)
            * 100.0
    } else {
        0.0
    };
    println!("Gap vs OS used_bytes: {gap_pct:.3}%, Top20 recognized: {top20_recognized}/20");
    assert!(gap_pct < 2.0, "volume gap must be < 2%");
}
