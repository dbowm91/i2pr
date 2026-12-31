#!/usr/bin/env python3
"""Extend only the disposable signed-package qualification harness."""
import pathlib
import sys

path = pathlib.Path(sys.argv[1]) / "crates/i2pr-daemon/src/app_runtime_qualification.rs"
source = path.read_text()
assert source.count("    fn signed_fixture_package_with_capabilities(") == 1
assert source.count("        expected_datagrams: usize,") == 1
marker = "    async fn wait_for_managed_transcripts("
assert source.count(marker) == 1
source = source.replace(marker, """    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    #[tokio::test]
    async fn signed_external_inherited_channel_deadline_and_cancellation() {
        let external = std::env::var_os(EXTERNAL_APP_BINARY).expect("external channel probe required");
        let bytes = std::fs::read(external).expect("external static app");
        let scratch = Scratch::new("external-channel");
        let root = scratch.path.join("managed-apps");
        let store = AppStateStore::open(&root).expect("state store opens");
        let app_id = AppId::parse("catalog.channel.samdeadline").expect("channel app id");
        let archive = scratch.path.join("channel.i2prapp");
        let publisher = signed_fixture_package_with_capabilities(&archive, &app_id, &bytes, &["sam"]);
        let installed = store.install_package(&archive).expect("signed probe installs");
        assert_eq!(installed.identity.app_id, app_id);
        store.mutate(|state| {
            state.trusted_publishers.push(publisher.clone());
            state.apps.push(AppPolicy {
                publisher_id: publisher.clone(),
                app_id: app_id.clone(),
                selected: Some(installed.identity.clone()),
                granted_capabilities: vec![Capability::Sam],
                launch_profile: Some(LaunchProfile::Secured),
                autostart: true,
                max_connections: 2,
                resource_ceilings: ResourceCeilings {
                    memory_bytes: Some(512 * 1024 * 1024),
                    open_files: Some(64),
                },
            });
            Ok(())
        }).expect("persist explicit trust and SAM grant");
        let (outcome, _) = run_persistent_catalog(&root, &[app_id], &BTreeSet::new(), 0).await;
        outcome.assert_succeeded("signed secured inherited channel");
        assert_eq!(outcome.detail("capabilities"), &serde_json::json!(["Sam"]));
        assert_eq!(outcome.detail("deadline"), &serde_json::json!(true));
        assert_eq!(outcome.detail("partial-write"), &serde_json::json!(3));
        assert_eq!(outcome.detail("partial-read"), &serde_json::json!(3));
        assert_eq!(outcome.detail("resumed"), &serde_json::json!({"ordered":true,"single-reply":true}));
        assert_eq!(outcome.detail("closed"), &serde_json::json!(true));
        assert_eq!(outcome.detail("mutation-terminal"), &serde_json::json!(true));
        assert_eq!((outcome.sessions, outcome.streams), (0, 0));
        println!("PASS: Secured inherited nonblocking fds, idle deadline, partial write/read resumption, close, terminal mutation, zero live handles");
    }

""" + marker)
before_cleanup = """        let (sessions, streams) = bridge.counts().await;

        // Closing the bridge closes its owned transport;"""
assert source.count(before_cleanup) == 1
source = source.replace(before_cleanup, """        if app_ids.len() == 1 && app_ids[0].as_str() == "catalog.channel.samdeadline" {
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                loop {
                    if bridge.counts().await == (0, 0) {
                        break;
                    }
                    tokio::time::sleep(POLL_STEP).await;
                }
            }).await.expect("manager must retire the canceled application session");
        }
        let (sessions, streams) = bridge.counts().await;

        // Closing the bridge closes its owned transport;""")
path.write_text(source)
