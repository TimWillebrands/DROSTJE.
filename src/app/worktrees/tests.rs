use super::*;
use std::prelude::rust_2024::test;

fn plan(gate: &WorktreeGate) -> WorktreePlan {
    let missing = std::env::temp_dir().join(format!("drostje-missing-{}", Uuid::new_v4()));
    WorktreePlan {
        gate: gate.clone(),
        id: Uuid::new_v4(),
        project_id: Uuid::from_u128(1),
        created_by: Uuid::from_u128(2),
        data_dir: missing.join("data"),
        root: missing.join("repository"),
        base: "main".into(),
        taken: HashSet::new(),
        branches: HashSet::new(),
    }
}

#[test]
fn a_worktree_is_created_only_after_the_project_creation_in_progress_finishes() {
    let gate = WorktreeGate::default();
    smol::block_on(async {
        let ungated = plan(&WorktreeGate::default());
        let started = std::time::Instant::now();
        assert!(
            ungated.create_in_turn().await.is_err(),
            "an open gate lets the plan run and fail"
        );
        let unhindered = started.elapsed();
        let running = gate.lock().await;
        let mut waiting = Box::pin(plan(&gate).create_in_turn());
        assert!(smol::future::poll_once(&mut waiting).await.is_none());
        smol::Timer::after(unhindered * 3).await;
        assert!(
            smol::future::poll_once(&mut waiting).await.is_none(),
            "a second creation in the same project waits for the first"
        );
        drop(running);
        assert!(
            waiting.await.is_err(),
            "after the first finishes the second runs and reports its own failure"
        );
    });
}
