//! Making a new Ardia profile (`profiles.create`), for the owner's "New Ardia profile…" button
//! and a Mono's `ardia.createProfile`.
//!
//! The new profile is always separate: zptah sends the name and nothing else, so never
//! `shareDataWith` (cookies, history and extensions of another profile). Nothing here changes which
//! profile a Mono uses, and Ardia is not started for it.
use super::*;

/// The longest name Ardia takes, counted as it counts it (UTF-16 code units).
const MAX_PROFILE_NAME: usize = 200;

/// The name as it is sent: trimmed, 1 to [`MAX_PROFILE_NAME`] characters, one line.
fn profile_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a name for the new Ardia profile.".into());
    }
    if name.encode_utf16().count() > MAX_PROFILE_NAME {
        return Err(format!(
            "An Ardia profile name is at most {MAX_PROFILE_NAME} characters."
        ));
    }
    if name.chars().any(char::is_control) {
        return Err("An Ardia profile name cannot contain control characters.".into());
    }
    Ok(name)
}

/// Whether two names are the same profile to `pick_profile`, which ignores case.
fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// An Ardia that has no `profiles.create` (the command adds its own hint to Ardia's message).
fn unknown_method(failure: &Failure) -> bool {
    matches!(failure, Failure::Refused { message, .. }
        if message.contains("There's no method") || message.contains("unknown_method"))
}

/// See [`Controller::set_only_profile_keeper`].
pub type OnlyProfileKeeper =
    std::sync::Arc<dyn Fn(&ArdiaProfile) -> Result<(), String> + Send + Sync>;

impl Controller {
    /// `keep` runs before zptah makes a second profile, with the one there is.
    pub fn set_only_profile_keeper(&self, keep: OnlyProfileKeeper) {
        *self.only_profile.lock().unwrap_or_else(|e| e.into_inner()) = Some(keep);
    }

    /// Makes an empty profile called `name`. A name that is taken (ignoring case) is refused, as
    /// two profiles of one name could not be told apart. When the reply is lost or unreadable the
    /// profiles are listed again before a failure is reported, so a retry makes no second one.
    pub fn create_profile(&self, name: &str) -> Result<ArdiaProfile, String> {
        let name = profile_name(name)?;
        // One at a time: two creations of one name must not both pass the check.
        let _one = self.create_lock.lock().unwrap_or_else(|e| e.into_inner());
        let before = self.profiles().map_err(|why| why.message())?;
        if let Some(taken) = before.iter().find(|p| same_name(&p.name, name)) {
            return Err(format!(
                "An Ardia profile called '{}' already exists. Choose another name.",
                taken.name
            ));
        }
        // "The only profile" stops meaning anything with two: whoever relies on it keeps it first.
        if let [only] = before.as_slice() {
            let keeper = self
                .only_profile
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(keep) = keeper {
                keep(only).map_err(|why| {
                    format!(
                        "The profile was not made: Dot's profile could not be saved first. {why}"
                    )
                })?;
            }
        }
        let params = json!({ "name": name });
        let failure = match self.keep_focus(|| self.cli.call("profiles.create", &params)) {
            Ok(reply) => match reply["id"].as_str() {
                Some(id) => {
                    return Ok(ArdiaProfile {
                        id: id.to_owned(),
                        name: reply["name"].as_str().unwrap_or(name).to_owned(),
                    });
                }
                None => Failure::Malformed("no profile id in the reply".into()),
            },
            Err(failure) => failure,
        };
        if unknown_method(&failure) {
            return Err("This Ardia cannot make profiles. Update Ardia, then try again.".into());
        }
        // Nothing was sent.
        if matches!(
            failure,
            Failure::ControlOff | Failure::NotInstalled | Failure::BudgetSpent
        ) {
            return Err(Self::readiness_of(failure).message());
        }
        let after = self.profiles().map_err(|_| {
            format!(
                "{} Ardia may or may not have made '{name}': look at its profiles before trying again.",
                failure.text()
            )
        })?;
        after
            .into_iter()
            .find(|p| same_name(&p.name, name) && !before.iter().any(|old| old.id == p.id))
            .ok_or_else(|| format!("Ardia did not make the profile. {}", failure.text()))
    }
}
