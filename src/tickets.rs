//! Short-lived authenticated envelopes keep credentials and signed URLs out of client IDs.

use aws_lc_rs::aead::{AES_256_GCM, Aad, Nonce, RandomizedNonceKey};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde::{Serialize, de::DeserializeOwned};
use suyori_plugin_sdk::SecretString;
use time::OffsetDateTime;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::BridgeError;
use crate::error::{Failure, Result};

const LIFETIME: i64 = 15 * 60;

pub(crate) struct Tickets {
    key: RandomizedNonceKey,
    audience: String,
}

#[derive(Clone, Copy)]
pub(crate) enum Scope {
    Login,
    Playback(Uuid, Uuid),
    Source(Uuid, Uuid),
}

impl Scope {
    fn limit(self) -> usize {
        match self {
            Self::Login => 4608,
            Self::Playback(..) => 1024,
            Self::Source(..) => 3072,
        }
    }

    fn binding(self) -> String {
        match self {
            Self::Login => "login".to_owned(),
            Self::Playback(profile, item) => format!("play/{profile}/{item}"),
            Self::Source(profile, item) => format!("source/{profile}/{item}"),
        }
    }
}

impl Tickets {
    pub(crate) fn new(
        secret: Option<&SecretString>,
        audience: &str,
    ) -> std::result::Result<Self, BridgeError> {
        let mut raw = Zeroizing::new([0u8; 32]);
        if let Some(input) = secret {
            let decoded = Zeroizing::new(
                STANDARD
                    .decode(input.expose())
                    .map_err(|_| BridgeError::TicketKey)?,
            );
            if decoded.len() != raw.len() {
                return Err(BridgeError::TicketKey);
            }
            raw.copy_from_slice(&decoded);
        } else {
            aws_lc_rs::rand::fill(&mut raw[..]).map_err(|_| BridgeError::Provider)?;
        }
        let key =
            RandomizedNonceKey::new(&AES_256_GCM, &raw[..]).map_err(|_| BridgeError::Provider)?;
        Ok(Self {
            key,
            audience: audience.to_owned(),
        })
    }

    fn aad(&self, scope: Scope) -> Aad<String> {
        Aad::from(format!(
            "suyori-jellyfin/v1/{}/{}",
            scope.binding(),
            self.audience
        ))
    }

    pub(crate) fn issue<T: Serialize>(
        &self,
        scope: Scope,
        data: &T,
        expires_at: Option<i64>,
    ) -> Result<String> {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let until = expires_at.unwrap_or(i64::MAX).min(now + LIFETIME);
        if until <= now {
            return Err(Failure::Gone);
        }
        let mut bytes =
            Zeroizing::new(serde_json::to_vec(&(until, data)).map_err(|_| Failure::Upstream)?);
        if bytes.len() > scope.limit() {
            return Err(Failure::Unsupported);
        }
        let nonce = self
            .key
            .seal_in_place_append_tag(self.aad(scope), &mut *bytes)
            .map_err(|_| Failure::Upstream)?;
        bytes.extend_from_slice(nonce.as_ref());
        let token = URL_SAFE_NO_PAD.encode(&*bytes);
        if token.len() > scope.limit() {
            return Err(Failure::Unsupported);
        }
        Ok(token)
    }

    pub(crate) fn read<T: DeserializeOwned>(&self, scope: Scope, token: &str) -> Result<T> {
        if token.len() > scope.limit() || token.len() < 38 {
            return Err(Failure::Unauthorized);
        }
        let mut bytes = Zeroizing::new(
            URL_SAFE_NO_PAD
                .decode(token)
                .map_err(|_| Failure::Unauthorized)?,
        );
        let end = bytes
            .len()
            .checked_sub(AES_256_GCM.nonce_len())
            .ok_or(Failure::Unauthorized)?;
        let (cipher, text) = bytes.split_at_mut(end);
        let nonce = Nonce::try_assume_unique_for_key(text).map_err(|_| Failure::Unauthorized)?;
        let plain = self
            .key
            .open_in_place(nonce, self.aad(scope), cipher)
            .map_err(|_| Failure::Unauthorized)?;
        let (until, data): (i64, T) =
            serde_json::from_slice(plain).map_err(|_| Failure::Unauthorized)?;
        if until <= OffsetDateTime::now_utc().unix_timestamp() {
            return Err(Failure::Gone);
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelopes_are_bound_to_deployment_profile_item_and_purpose() {
        let secret = SecretString::new(STANDARD.encode([42u8; 32]));
        let key = Tickets::new(Some(&secret), "one").unwrap();
        let profile = Uuid::from_u128(1);
        let item = Uuid::from_u128(2);
        let scope = Scope::Source(profile, item);
        let token = key.issue(scope, &"short lived", None).unwrap();
        assert_eq!(key.read::<String>(scope, &token).unwrap(), "short lived");
        for other in [
            Scope::Login,
            Scope::Source(profile, profile),
            Scope::Source(item, item),
            Scope::Playback(profile, item),
        ] {
            assert!(key.read::<String>(other, &token).is_err());
        }
        let other = Tickets::new(Some(&secret), "two").unwrap();
        assert!(other.read::<String>(scope, &token).is_err());
        assert!(key.issue(scope, &"expired", Some(1)).is_err());
        assert!(key.issue(scope, &"x".repeat(4000), None).is_err());
        assert!(key.read::<String>(scope, &format!("{token}x")).is_err());
        assert!(Tickets::new(Some(&SecretString::new("missing")), "one").is_err());
    }
}
