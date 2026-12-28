//! The profiles that projects name, and the accounts that come with them.

use crate::{
    domain::{Named, ProfileUse, Refusal},
    store::{Change, StoreError, agents, commands::in_change},
};
use std::collections::BTreeSet;

const ELSEWHERE: &str = "the account of this profile is not for this project: it is only for \
    others, or the project takes only accounts that are limited to it";

/// Find a profile that a project names and whose account is not for it: the
/// account is limited to others, or it is open and the project takes only its
/// own. A profile without an account runs on one that is open.
macro_rules! elsewhere {
    ($where:literal) => {
        concat!(
            "SELECT n.profile_id FROM project_profiles n \
             JOIN projects j ON j.id = n.project_id JOIN profiles p ON p.id = n.profile_id \
             WHERE ",
            $where,
            " AND NOT EXISTS (SELECT 1 FROM account_projects a \
             WHERE a.account_id = p.account_id AND a.project_id = j.id) \
             AND (j.own_accounts OR EXISTS (SELECT 1 FROM account_projects a \
             WHERE a.account_id = p.account_id)) ORDER BY n.profile_id LIMIT 1"
        )
    };
}
/// Lock the profiles that a project names, then their accounts, and refuse a
/// profile that is not there. The project itself is locked after them.
pub(super) async fn lock(
    change: &mut Change,
    named: &[(ProfileUse, String)],
) -> Result<(), Refusal> {
    let mut accounts = BTreeSet::new();
    // In one order for everyone, so that no two changes wait for each other.
    for id in named.iter().map(|(_, id)| id).collect::<BTreeSet<_>>() {
        let Some(account) = agents::lock_profile(change, id).await? else {
            return Err(at(named, id, "there is no such profile"));
        };
        accounts.extend(account);
    }
    for account in accounts {
        agents::lock_account(change, &account).await?;
    }
    Ok(())
}

/// The refusal of the profile `id`, where the project names it first.
fn at(named: &[(ProfileUse, String)], id: &str, why: &'static str) -> Refusal {
    let found = named.iter().find(|(_, one)| one == id);
    let place = found.map_or(ProfileUse::Default, |(place, _)| *place);
    Refusal::Unfit(Named::Profile(place), why)
}

/// Make these the profiles that a project names, and refuse one whose account is
/// not for the project.
pub(super) async fn link(
    change: &mut Change,
    project: &str,
    named: &[(ProfileUse, String)],
) -> Result<(), Refusal> {
    const CLEAR: &str = "DELETE FROM project_profiles WHERE project_id = $1";
    const ADD: &str = "INSERT INTO project_profiles (project_id, profile_id) \
        VALUES ($1, $2) ON CONFLICT DO NOTHING";
    in_change!(change, connection => {
        let clear = sqlx::query(CLEAR).bind(project).execute(&mut *connection).await;
        clear.map_err(StoreError::from)?;
        for (_, id) in named {
            let add = sqlx::query(ADD).bind(project).bind(id).execute(&mut *connection).await;
            add.map_err(StoreError::from)?;
        }
    });
    let elsewhere = first(change, elsewhere!("n.project_id = $1"), project).await?;
    elsewhere.map_or(Ok(()), |id| Err(at(named, &id, ELSEWHERE)))
}

async fn first(
    change: &mut Change,
    query: &'static str,
    id: &str,
) -> Result<Option<String>, StoreError> {
    Ok(in_change!(change, connection => {
        sqlx::query_scalar(query).bind(id).fetch_optional(connection).await?
    }))
}

/// Whether a project names the profile `id`, which is locked, and its account is
/// not for that project.
pub async fn is_profile_elsewhere(change: &mut Change, id: &str) -> Result<bool, StoreError> {
    let found = first(change, elsewhere!("n.profile_id = $1"), id).await?;
    Ok(found.is_some())
}

/// The same for all profiles with the account `id`, which is locked.
pub async fn is_account_elsewhere(change: &mut Change, id: &str) -> Result<bool, StoreError> {
    let found = first(change, elsewhere!("p.account_id = $1"), id).await?;
    Ok(found.is_some())
}
