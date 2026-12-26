/*
 *  spyland-lib — public library API for accessing spyland
 *  part of the spyland project
 *  Copyright (C) 2026 Ilya Korobov (NonExistPlayer)
 *  SPDX-License-Identifier: GPL-3.0-or-later
 */

use spyland_core::{Session, State};
use sqlx::{SqlitePool, query};

use crate::db::{Database, SessionSql};

#[sqlx::test]
async fn create_test(pool: SqlitePool) {
    let mut db = Database::from_pool(pool).await.unwrap();

    db.create().await.unwrap();

    assert_eq!(db.version, super::schema::VERSION);
}

#[sqlx::test]
async fn insert_test(pool: SqlitePool) {
    let mut db = Database::from_pool(pool).await.unwrap();

    db.create().await.unwrap();

    let session = Session {
        start: 1,
        end: 16,
        state: State::Active {
            app_id: "example_test_app_id".into(),
            workspace: None,
        },
    };

    let result = db.insert(session.into()).await.unwrap();

    assert_eq!(result.rows_affected(), 1);
}

#[sqlx::test]
async fn insert_integrity_test(pool: SqlitePool) {
    let mut db = Database::from_pool(pool).await.unwrap();

    db.create().await.unwrap();

    const START: i64 = 1;
    const END: i64 = 31;
    const APP_ID: &str = "steam";
    const WORKSPACE: i32 = 3;

    let session = Session {
        start: START,
        end: END,
        state: State::Active {
            app_id: APP_ID.into(),
            workspace: Some(WORKSPACE),
        },
    };

    let result = db.insert(session.into()).await.unwrap();

    assert_eq!(result.rows_affected(), 1);

    let result = query!("SELECT start, end, app_id, workspace FROM sessions")
        .fetch_one(&db.pool)
        .await
        .unwrap();

    assert_eq!(result.start, START);
    assert_eq!(result.end, END);
    assert_eq!(result.app_id, Some(APP_ID.into()));
    assert_eq!(result.workspace, Some(WORKSPACE as i64));
}

#[test]
fn session_mapping_test() {
    const START: i64 = 1;
    const END: i64 = 16;

    const APP_ID: &str = "example_test_app_id";
    const WORKSPACE: i32 = 2;

    let session = Session {
        start: START,
        end: END,

        state: State::Active {
            app_id: APP_ID.into(),
            workspace: Some(WORKSPACE),
        },
    };

    let session_sql: SessionSql = session.into();

    assert_eq!(session_sql.start, START);
    assert_eq!(session_sql.end, END);
    assert_eq!(session_sql.app_id, Some(APP_ID.into()));
    assert_eq!(session_sql.workspace, Some(WORKSPACE as i64));

    let session2: Session = session_sql.into();

    assert_eq!(session2.start, START);
    assert_eq!(session2.end, END);
    assert!(matches!(
        session2.state,
        State::Active {
            app_id,
            workspace: Some(WORKSPACE),
        } if app_id == APP_ID
    ));
}

#[sqlx::test]
async fn update_by_rowid_test(pool: SqlitePool) {
    let mut db = Database::from_pool(pool).await.unwrap();

    db.create().await.unwrap();

    let session1 = Session {
        start: 1,
        end: 16,
        state: State::Active {
            app_id: "firefox".into(),
            workspace: Some(1),
        },
    };

    db.insert(session1.into()).await.unwrap();

    const UPDATED_END: i64 = 50;
    const UPDATED_APP_ID: &str = "chromium";

    let updated_session = SessionSql {
        start: 1,
        end: UPDATED_END,
        app_id: Some(UPDATED_APP_ID.into()),
        workspace: Some(1),
    };

    let result = db.update_by_rowid(1, updated_session).await.unwrap();
    assert_eq!(result.rows_affected(), 1);

    let sessions = db.query_all().await.unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].end, UPDATED_END);
    assert_eq!(sessions[0].app_id, Some("chromium".into()));
}

#[sqlx::test]
async fn update_last_test(pool: SqlitePool) {
    let mut db = Database::from_pool(pool).await.unwrap();

    db.create().await.unwrap();

    const S1_END: i64 = 20;

    let session1 = Session {
        start: 1,
        end: S1_END,
        state: State::Active {
            app_id: "firefox".into(),
            workspace: None,
        },
    };

    const START: i64 = 20;
    const APP_ID: &str = "steam";
    const S2_END: i64 = 60;

    let session2 = Session {
        start: START,
        end: 40,
        state: State::Active {
            app_id: APP_ID.into(),
            workspace: Some(2),
        },
    };

    db.insert(session1.into()).await.unwrap();
    db.insert(session2.into()).await.unwrap();

    let updated_last = SessionSql {
        start: START,
        end: S2_END,
        app_id: Some(APP_ID.into()),
        workspace: Some(2),
    };

    let result = db.update_last(updated_last).await.unwrap();
    assert_eq!(result.rows_affected(), 1);

    let sessions = db.query_all().await.unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].end, S1_END);
    assert_eq!(sessions[1].end, S2_END);
}

#[sqlx::test]
async fn query_filtered_test(pool: SqlitePool) {
    use crate::db::{QueryFilter, SortOrder};

    let mut db = Database::from_pool(pool).await.unwrap();
    db.create().await.unwrap();

    const S1_APP_ID: &str = "firefox";
    const S2_APP_ID: &str = "chromium";
    const S3_APP_ID: &str = "steam";

    let s1 = Session {
        start: 10,
        end: 15,
        state: State::Active {
            app_id: S1_APP_ID.into(),
            workspace: Some(1),
        },
    };
    let s2 = Session {
        start: 20,
        end: 35,
        state: State::Active {
            app_id: S2_APP_ID.into(),
            workspace: Some(2),
        },
    };
    let s3 = Session {
        start: 30,
        end: 32,
        state: State::Active {
            app_id: S3_APP_ID.into(),
            workspace: Some(3),
        },
    };

    db.insert(s1.into()).await.unwrap();
    db.insert(s2.into()).await.unwrap();
    db.insert(s3.into()).await.unwrap();

    // 1. Test sessions that overlap the query range, including sessions that cross either edge.
    let results = db
        .query_filtered(QueryFilter {
            from: Some(12),
            to: Some(34),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].app_id, Some(S1_APP_ID.into()));
    assert_eq!(results[1].app_id, Some(S2_APP_ID.into()));
    assert_eq!(results[2].app_id, Some(S3_APP_ID.into()));

    // A session that contains the entire requested range also intersects it.
    let results = db
        .query_filtered(QueryFilter {
            from: Some(12),
            to: Some(14),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].app_id, Some(S1_APP_ID.into()));

    // An inverted range is empty, even if a session spans both bounds.
    let results = db
        .query_filtered(QueryFilter {
            from: Some(14),
            to: Some(12),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(results.is_empty());

    // 2. Test sort_by_duration ascending
    let results = db
        .query_filtered(QueryFilter {
            sort_by_duration: Some(SortOrder::Ascending),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].app_id, Some(S3_APP_ID.into()));
    assert_eq!(results[1].app_id, Some(S1_APP_ID.into()));
    assert_eq!(results[2].app_id, Some(S2_APP_ID.into()));

    // 3. Test sort_by_duration descending
    let results = db
        .query_filtered(QueryFilter {
            sort_by_duration: Some(SortOrder::Descending),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].app_id, Some(S2_APP_ID.into()));
    assert_eq!(results[1].app_id, Some(S1_APP_ID.into()));
    assert_eq!(results[2].app_id, Some(S3_APP_ID.into()));

    // 4. Test sort_by_start descending with limit & offset
    let results = db
        .query_filtered(QueryFilter {
            sort_by_start: Some(SortOrder::Descending),
            limit: Some(2),
            offset: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].app_id, Some(S2_APP_ID.into()));
    assert_eq!(results[1].app_id, Some(S1_APP_ID.into()));

    // 5. Test query_last helper
    let results = db.query_last(2).await.unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].app_id, Some(S3_APP_ID.into()));
    assert_eq!(results[1].app_id, Some(S2_APP_ID.into()));

    // 6. Test query_range helper
    let results = db.query_range(12, 14).await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].app_id, Some(S1_APP_ID.into()));
}
