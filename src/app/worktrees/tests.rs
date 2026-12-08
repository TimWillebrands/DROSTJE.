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

fn recorded(path: &str, live: bool) -> Worktree {
    Worktree {
        id: Uuid::new_v4(),
        project_id: Uuid::from_u128(1),
        path: PathBuf::from(path),
        codename: "amber-heron".into(),
        branch: "drostje/amber-heron".into(),
        base: "main".into(),
        named: false,
        created_by: Uuid::from_u128(2),
        created_at: "2026-12-08T00:00:00Z".into(),
        removed_at: (!live).then(|| "2026-12-08T01:00:00Z".into()),
        adopted: false,
    }
}

#[test]
fn other_worktrees_are_every_listed_one_except_the_project_root_and_live_recorded_ones() {
    let linked = |path: &str, branch: Option<&str>| platform::LinkedWorktree {
        path: PathBuf::from(path),
        branch: branch.map(str::to_owned),
    };
    let listed = [
        linked("/dev/CootjePlatform", Some("main")),
        linked(
            "/data/worktrees/CootjePlatform/amber-heron",
            Some("drostje/amber-heron"),
        ),
        linked(
            "/data/worktrees/CootjePlatform/bold-otter",
            Some("drostje/bold-otter"),
        ),
        linked("/dev/worktrees/CootjePlatform/2555", Some("2555-skip")),
        linked(
            "/dev/worktrees/CootjePlatform/brave-nutmeg/CootjePlatform",
            None,
        ),
    ];
    let live = recorded("/data/worktrees/CootjePlatform/amber-heron", true);
    let removed = recorded("/data/worktrees/CootjePlatform/bold-otter", false);
    let others = other_worktrees(
        &listed,
        Path::new("/dev/CootjePlatform"),
        &[&live, &removed],
    );
    assert_eq!(
        others,
        vec![
            OtherWorktree {
                path: PathBuf::from("/data/worktrees/CootjePlatform/bold-otter"),
                name: "bold-otter".into(),
                branch: Some("drostje/bold-otter".into()),
            },
            OtherWorktree {
                path: PathBuf::from("/dev/worktrees/CootjePlatform/2555"),
                name: "2555".into(),
                branch: Some("2555-skip".into()),
            },
            OtherWorktree {
                path: PathBuf::from("/dev/worktrees/CootjePlatform/brave-nutmeg/CootjePlatform"),
                name: "brave-nutmeg/CootjePlatform".into(),
                branch: None,
            },
        ]
    );
}

#[test]
fn an_adopted_worktree_has_no_merge_base_so_its_branch_is_never_deleted() {
    let created = recorded("/data/worktrees/repo/amber-heron", true);
    assert_eq!(created.merge_base(), Some("main"));
    let adopted = Worktree {
        adopted: true,
        ..created
    };
    assert_eq!(adopted.merge_base(), None);
}
