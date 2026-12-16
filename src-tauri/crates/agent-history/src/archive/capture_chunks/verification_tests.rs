//! Native encoding does not own an archive decoder permit.
use crate::Archive;

#[test]
fn lane_encodes_while_a_retained_scan_owns_the_permit() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let permit = archive.jobs.enter_scan(&Default::default()).unwrap();
    let (finished, result) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let slice = super::Payload::prepare(
                &archive,
                vec![42; 256 * 1024],
                super::SliceCodec::Zstd,
                true,
                Some(&vault_store::CancelToken::new()),
            );
            finished.send(slice.is_ok()).unwrap();
        });
        let observed = result.recv_timeout(std::time::Duration::from_secs(1));
        drop(permit);
        assert_eq!(observed, Ok(true));
    });
}
