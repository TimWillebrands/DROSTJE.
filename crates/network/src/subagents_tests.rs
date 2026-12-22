fn child_of(parent: &Peer) -> Peer {
    Peer {
        parent: Some(parent.thread),
        ..peer(parent.space, "Child")
    }
}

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
        let child = child_of(&parent);
        parent.status = "Working".into();
        fixture
            .network
            .sync(vec![parent.clone(), child.clone()])
            .await
            .unwrap();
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
        assert_eq!(message.group, Some(parent.thread));
        assert!(saved.members.is_empty());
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
fn a_claude_parent_receives_pending_reports_together_without_mixing_peer_mail() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let mut parent = peer(Uuid::new_v4(), "Parent");
        parent.harness = "claude-code".into();
        let a = child_of(&parent);
        let b = child_of(&parent);
        let network = &fixture.network;
        parent.status = "Working".into();
        network
            .sync(vec![parent.clone(), a.clone(), b.clone()])
            .await
            .unwrap();
        let first = network
            .report(a.thread, parent.thread, completed(), "One".into())
            .await
            .unwrap();
        let second = network
            .report(b.thread, parent.thread, completed(), "Two".into())
            .await
            .unwrap();
        network
            .call(
                token(&a),
                Action::Send {
                    recipient: parent.thread,
                    body: "A separate message".into(),
                    priority: Priority::Normal,
                },
            )
            .await
            .unwrap();
        assert!(network.claim(token(&parent)).await.unwrap().is_none());
        parent.status = "Idle".into();
        network.sync(vec![parent.clone(), a, b]).await.unwrap();
        let batch = network.claim(token(&parent)).await.unwrap().unwrap();
        assert_eq!(
            batch
                .messages
                .iter()
                .map(|message| message.id)
                .collect::<Vec<_>>(),
            [first, second]
        );
        network
            .finish(batch.attempt, DeliveryOutcome::Delivered)
            .await
            .unwrap();
        for (id, body) in [(first, "One"), (second, "Two")] {
            let history = network
                .call(
                    token(&parent),
                    Action::History {
                        message: Some(id),
                        query: None,
                    },
                )
                .await
                .unwrap();
            assert_eq!(history["messages"][0]["body"], body);
        }
        let mail = network.claim(token(&parent)).await.unwrap().unwrap();
        assert_eq!(mail.messages[0].body, "A separate message");
        assert!(mail.messages[0].report.is_none());
    });
}

#[test]
fn space_inbound_and_leave_do_not_interrupt_private_reports() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let parent = peer(Uuid::new_v4(), "Parent");
        let child = child_of(&parent);
        let network = &fixture.network;
        network
            .sync(vec![parent.clone(), child.clone()])
            .await
            .unwrap();
        network.set_joined(parent.thread, true).await.unwrap();
        set_inbound(&fixture, &parent, InboundPolicy::Hold).await;
        let id = network
            .report(child.thread, parent.thread, completed(), "Done".into())
            .await
            .unwrap();
        set_inbound(&fixture, &parent, InboundPolicy::Refuse).await;
        network.set_joined(parent.thread, false).await.unwrap();
        let batch = network.claim(token(&parent)).await.unwrap().unwrap();
        assert_eq!(batch.messages[0].id, id);
        network
            .finish(batch.attempt, DeliveryOutcome::Delivered)
            .await
            .unwrap();
        assert!(fixture.saved().await.members.is_empty());
    });
}

#[test]
fn private_followups_and_replies_cannot_cross_groups_or_reach_space_peers() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let parent = peer(Uuid::new_v4(), "Parent");
        let child = child_of(&parent);
        let sibling = child_of(&parent);
        let outsider = peer(parent.space, "Other head");
        let network = &fixture.network;
        network
            .sync(vec![
                parent.clone(),
                child.clone(),
                sibling.clone(),
                outsider.clone(),
            ])
            .await
            .unwrap();
        assert!(network.set_joined(child.thread, true).await.is_err());
        let id = fixture.send(&parent, &child, "follow up").await;
        let incoming = network.call(token(&child), Action::Inbox).await.unwrap();
        assert_eq!(incoming["messages"][0]["id"], json!(id));
        let reply = network
            .call(
                token(&child),
                Action::Reply {
                    message: id,
                    body: "yes".into(),
                    priority: Priority::Normal,
                },
            )
            .await
            .unwrap();
        let result = network
            .call(
                token(&parent),
                Action::Wait {
                    event: format!("reply:{id}"),
                    timeout_ms: 1000,
                },
            )
            .await
            .unwrap();
        assert_eq!(result["messages"][0]["id"], reply["message"]["id"]);
        assert_eq!(result["messages"][0]["group"], json!(parent.thread));
        network.set_joined(parent.thread, true).await.unwrap();
        network.set_joined(outsider.thread, true).await.unwrap();
        assert!(network.call(token(&child), Action::Members).await.is_err());
        for (from, to) in [(&child, &outsider), (&outsider, &child), (&child, &sibling)] {
            assert!(
                network
                    .call(
                        token(from),
                        Action::Send {
                            recipient: to.thread,
                            body: "no".into(),
                            priority: Priority::Normal
                        }
                    )
                    .await
                    .is_err()
            );
        }
        let broadcast = network
            .call(
                token(&outsider),
                Action::Broadcast {
                    body: "heads".into(),
                    priority: Priority::Normal,
                },
            )
            .await
            .unwrap();
        let deliveries = broadcast["message"]["deliveries"].as_array().unwrap();
        assert_eq!(deliveries.len(), 1);
        assert_eq!(deliveries[0]["recipient"], json!(parent.thread));
        let history = network
            .call(
                token(&sibling),
                Action::History {
                    message: None,
                    query: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(history["messages"], json!([]));
    });
}

#[test]
fn reports_need_a_direct_parent_in_one_space_but_no_live_child_token() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let parent = peer(Uuid::new_v4(), "Parent");
        let mut child = child_of(&parent);
        let outsider = peer(Uuid::new_v4(), "Outsider");
        let unjoined = peer(parent.space, "Unjoined");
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
        assert!(
            !fixture
                .store
                .snapshot()
                .await
                .unwrap()
                .settings
                .contains_key(SETTING)
        );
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
fn former_child_memberships_become_private_without_dropping_followups() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let parent = peer(Uuid::new_v4(), "Parent");
        let mut child = peer(parent.space, "Former member");
        fixture.join(&[parent.clone(), child.clone()]).await;
        let id = fixture.send(&parent, &child, "Continue").await;
        child.parent = Some(parent.thread);
        fixture
            .network
            .sync(vec![parent.clone(), child.clone()])
            .await
            .unwrap();
        let saved = fixture.saved().await;
        assert_eq!(saved.members.len(), 1);
        assert_eq!(saved.members[0].thread, parent.thread);
        assert_eq!(saved_report(&saved, id).group, Some(parent.thread));
        let batch = fixture.network.claim(token(&child)).await.unwrap().unwrap();
        assert_eq!(batch.messages[0].id, id);
        assert!(
            fixture
                .network
                .call(token(&child), Action::Members)
                .await
                .is_err()
        );
    });
}
#[test]
fn a_report_in_flight_at_restart_becomes_unknown_and_is_never_redelivered() {
    smol::block_on(async {
        let fixture = Fixture::new();
        let mut parent = peer(Uuid::new_v4(), "Parent");
        let child = child_of(&parent);
        fixture
            .network
            .sync(vec![parent.clone(), child.clone()])
            .await
            .unwrap();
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
        let parent = peer(Uuid::new_v4(), "Parent");
        let child = child_of(&parent);
        fixture
            .network
            .sync(vec![parent.clone(), child.clone()])
            .await
            .unwrap();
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
