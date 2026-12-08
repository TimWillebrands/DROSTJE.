fn completed() -> SubagentReport {
    SubagentReport {
        turn: Uuid::new_v4(),
        outcome: subagents::SubagentReportOutcome::Completed,
        truncated: false,
    }
}

fn saved_report(snapshot: &NetworkSnapshot, id: Uuid) -> &NetworkMessage {
    snapshot
        .messages
        .iter()
        .find(|message| message.id == id)
        .unwrap()
}

async fn set_inbound(fixture: &Fixture, peer: &Peer, policy: InboundPolicy) {
    fixture
        .network
        .call(token(peer), Action::SetInbound { policy })
        .await
        .unwrap();
}

#[test]
fn a_report_is_queued_for_the_parent_and_claimed_like_a_normal_message() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let mut parent = peer(Uuid::new_v4(), "Parent");
        let child = peer(parent.space, "Child");
        parent.status = "Working".into();
        fixture.join(&[parent.clone(), child.clone()]).await;
        let report = SubagentReport {
            turn: Uuid::new_v4(),
            outcome: subagents::SubagentReportOutcome::Failed {
                reason: "Exit 1".into(),
            },
            truncated: true,
        };
        let id = within(fixture.network.report(
            child.thread,
            parent.thread,
            report.clone(),
            "  Tests fail in crates/store.\n".into(),
        ))
        .await
        .unwrap();
        let saved = fixture.saved().await;
        let message = saved_report(&saved, id);
        assert_eq!(message.sender, child.thread);
        assert_eq!(message.body, "Tests fail in crates/store.");
        assert_eq!(message.priority, Priority::Normal);
        assert_eq!(message.report.as_ref(), Some(&report));
        assert!(!message.broadcast && !message.expect_reply);
        assert_eq!(message.deliveries.len(), 1);
        assert_eq!(message.deliveries[0].recipient, parent.thread);
        assert_eq!(message.deliveries[0].state, DeliveryState::Queued);
        assert!(
            fixture
                .network
                .claim(token(&parent))
                .await
                .unwrap()
                .is_none()
        );
        parent.status = "Idle".into();
        fixture
            .network
            .sync(vec![parent.clone(), child.clone()])
            .await
            .unwrap();
        let batch = fixture
            .network
            .claim(token(&parent))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(batch.messages.len(), 1);
        assert_eq!(batch.messages[0].id, id);
        assert_eq!(batch.messages[0].report.as_ref(), Some(&report));
        fixture
            .network
            .finish(batch.attempt, DeliveryOutcome::Delivered)
            .await
            .unwrap();
        assert_eq!(
            saved_report(&fixture.saved().await, id).deliveries[0].state,
            DeliveryState::Delivered
        );
        validate_snapshot(&fixture.saved().await).unwrap();
    });
}

#[test]
fn hold_keeps_a_report_in_the_inbox_and_refuse_marks_it_refused() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let parent = peer(Uuid::new_v4(), "Parent");
        let child = peer(parent.space, "Child");
        fixture.join(&[parent.clone(), child.clone()]).await;
        set_inbound(&fixture, &parent, InboundPolicy::Hold).await;
        let held = fixture
            .network
            .report(child.thread, parent.thread, completed(), "Done".into())
            .await
            .unwrap();
        assert!(
            fixture
                .network
                .claim(token(&parent))
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            saved_report(&fixture.saved().await, held).deliveries[0].state,
            DeliveryState::Queued
        );
        let inbox = fixture
            .network
            .call(token(&parent), Action::Inbox)
            .await
            .unwrap();
        assert_eq!(inbox["messages"][0]["id"], json!(held));
        assert_eq!(
            inbox["messages"][0]["report"]["outcome"]["status"],
            "completed"
        );
        assert_eq!(
            saved_report(&fixture.saved().await, held).deliveries[0].state,
            DeliveryState::Read
        );
        set_inbound(&fixture, &parent, InboundPolicy::Refuse).await;
        let refused = fixture
            .network
            .report(
                child.thread,
                parent.thread,
                completed(),
                "Done again".into(),
            )
            .await
            .unwrap();
        assert!(matches!(
            saved_report(&fixture.saved().await, refused).deliveries[0].state,
            DeliveryState::Refused { .. }
        ));
        set_inbound(&fixture, &parent, InboundPolicy::Accept).await;
        assert!(
            fixture
                .network
                .claim(token(&parent))
                .await
                .unwrap()
                .is_none()
        );
    });
}

#[test]
fn reports_need_both_threads_joined_in_one_space_but_no_live_child_token() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let parent = peer(Uuid::new_v4(), "Parent");
        let mut child = peer(parent.space, "Child");
        let outsider = peer(Uuid::new_v4(), "Outsider");
        let unjoined = peer(parent.space, "Unjoined");
        fixture
            .join(&[parent.clone(), child.clone(), outsider.clone()])
            .await;
        fixture
            .network
            .sync(vec![
                parent.clone(),
                child.clone(),
                outsider.clone(),
                unjoined.clone(),
            ])
            .await
            .unwrap();
        let before = fixture.saved().await;
        for (from, to) in [
            (unjoined.thread, parent.thread),
            (child.thread, unjoined.thread),
            (child.thread, outsider.thread),
            (outsider.thread, parent.thread),
            (Uuid::new_v4(), parent.thread),
            (child.thread, child.thread),
        ] {
            assert!(
                fixture
                    .network
                    .report(from, to, completed(), "Done".into())
                    .await
                    .is_err()
            );
        }
        assert!(
            fixture
                .network
                .report(child.thread, parent.thread, completed(), " ".into())
                .await
                .is_err()
        );
        assert_eq!(fixture.saved().await, before);
        child.token = None;
        fixture
            .network
            .sync(vec![parent.clone(), child.clone(), outsider.clone()])
            .await
            .unwrap();
        let id = fixture
            .network
            .report(child.thread, parent.thread, completed(), "Done".into())
            .await
            .unwrap();
        assert_eq!(
            saved_report(&fixture.saved().await, id).deliveries[0].state,
            DeliveryState::Queued
        );
    });
}

#[test]
fn a_report_in_flight_at_restart_becomes_unknown_and_is_never_redelivered() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let mut parent = peer(Uuid::new_v4(), "Parent");
        let child = peer(parent.space, "Child");
        fixture.join(&[parent.clone(), child.clone()]).await;
        let report = completed();
        let id = fixture
            .network
            .report(child.thread, parent.thread, report.clone(), "Done".into())
            .await
            .unwrap();
        let attempt = fixture
            .network
            .claim(token(&parent))
            .await
            .unwrap()
            .unwrap()
            .attempt;
        let Fixture {
            network,
            updates,
            store,
            directory,
        } = fixture;
        store.flush().await.unwrap();
        drop(network);
        drop(updates);
        drop(store);
        let store = reopen(&directory.0);
        let workspace = store.snapshot().await.unwrap();
        let (network, updates) =
            Network::start(store.clone(), workspace.settings.get(SETTING)).unwrap();
        network.flush().await.unwrap();
        let restarted = updates.recv().await.unwrap();
        let message = saved_report(&restarted, id);
        assert_eq!(message.report.as_ref(), Some(&report));
        assert!(matches!(
            message.deliveries[0].state,
            DeliveryState::Unknown { .. }
        ));
        assert_eq!(message.deliveries[0].attempt, Some(attempt));
        parent.token = Some(Uuid::new_v4());
        network
            .sync(vec![parent.clone(), child.clone()])
            .await
            .unwrap();
        assert!(network.claim(token(&parent)).await.unwrap().is_none());
        let inbox = network.call(token(&parent), Action::Inbox).await.unwrap();
        assert!(inbox["messages"].as_array().unwrap().is_empty());
        drop(network);
        drop(updates);
        drop(store);
        let store = reopen(&directory.0);
        let workspace = store.snapshot().await.unwrap();
        let (network, _updates) =
            Network::start(store.clone(), workspace.settings.get(SETTING)).unwrap();
        network.flush().await.unwrap();
        network.sync(vec![parent.clone(), child]).await.unwrap();
        assert!(network.claim(token(&parent)).await.unwrap().is_none());
    });
}

#[test]
fn saved_snapshots_without_report_fields_still_load() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let a = peer(Uuid::new_v4(), "Alice");
        let b = peer(a.space, "Bob");
        fixture.join(&[a.clone(), b.clone()]).await;
        let id = fixture.send(&a, &b, "Plain message").await;
        let saved = serde_json::to_value(fixture.saved().await).unwrap();
        assert!(saved["messages"][0].get("report").is_none());
        let directory = Directory::new();
        let store = Store::open(directory.0.clone()).unwrap();
        let (network, updates) = Network::start(store, Some(&saved)).unwrap();
        network.flush().await.unwrap();
        let loaded = updates.recv().await.unwrap();
        assert_eq!(loaded.messages[0].id, id);
        assert_eq!(loaded.messages[0].report, None);
        let mut oversized = NetworkSnapshot::clone(&loaded);
        oversized.messages[0].report = Some(SubagentReport {
            outcome: subagents::SubagentReportOutcome::Failed {
                reason: "x".repeat(MAX_CONTEXT_BYTES + 1),
            },
            ..completed()
        });
        assert!(validate_snapshot(&oversized).is_err());
        oversized.messages[0].report = Some(completed());
        validate_snapshot(&oversized).unwrap();
    });
}

#[test]
fn agent_network_actions_cannot_carry_a_report() {
    let report = serde_json::to_value(completed()).unwrap();
    let recipient = Uuid::new_v4();
    for action in [
        json!({"action": "send", "recipient": recipient, "body": "Done", "report": report}),
        json!({"action": "broadcast", "body": "Done", "report": report}),
        json!({"action": "reply", "message": recipient, "body": "Done", "report": report}),
        json!({"action": "report", "recipient": recipient, "body": "Done"}),
    ] {
        assert!(
            serde_json::from_value::<Action>(action.clone()).is_err(),
            "{action} must be rejected"
        );
    }
}

#[test]
fn a_report_with_an_overlong_reason_is_delivered_with_the_reason_cut_on_a_char_boundary() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let child = peer(Uuid::new_v4(), "Child");
        let parent = peer(child.space, "Parent");
        fixture.join(&[child.clone(), parent.clone()]).await;
        let reason = "界".repeat(MAX_CONTEXT_BYTES);
        for outcome in [
            subagents::SubagentReportOutcome::Failed {
                reason: reason.clone(),
            },
            subagents::SubagentReportOutcome::Unknown {
                reason: reason.clone(),
            },
        ] {
            let report = SubagentReport {
                turn: Uuid::new_v4(),
                outcome,
                truncated: false,
            };
            let id = fixture
                .network
                .report(child.thread, parent.thread, report, "last words".into())
                .await
                .expect("an overlong reason still reaches the parent");
            let saved = fixture.saved().await;
            let delivered = saved
                .messages
                .iter()
                .find(|message| message.id == id)
                .and_then(|message| message.report.as_ref())
                .and_then(|report| report.outcome.reason())
                .expect("the delivered report keeps a reason")
                .to_owned();
            assert!(delivered.len() <= MAX_CONTEXT_BYTES);
            assert!(reason.starts_with(&delivered));
            assert!(delivered.len() > MAX_CONTEXT_BYTES - 4);
        }
    });
}
