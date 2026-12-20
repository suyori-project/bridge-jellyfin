//! Verify the caller's active Core session and chosen profile on every protected route.

use std::{collections::HashMap, sync::Arc};

use axum::{
    Json,
    extract::{Path, Request, State},
    middleware::Next,
    response::Response,
};
use http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use suyori_contracts::suyori::api::v1::{ListProfilesRequest, LogoutRequest, Profile};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::client::Api;
use crate::error::{Failure, Result};
use crate::tickets::Scope;
use crate::{Shared, ids};

#[derive(Deserialize)]
struct Credentials {
    #[serde(rename = "Username", alias = "username", alias = "UserName")]
    name: String,
    #[serde(rename = "Pw", alias = "pw")]
    password: String,
}

impl Drop for Credentials {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

#[derive(Serialize, Deserialize)]
struct Grant(Uuid, String);

impl Drop for Grant {
    fn drop(&mut self) {
        self.1.zeroize();
    }
}

pub(crate) struct User {
    pub id: Uuid,
    name: String,
}

impl User {
    pub fn dto(&self, state: &Shared) -> Value {
        json!({
            "Id":self.id.simple().to_string(),
            "Name":self.name,
            "ServerId":state.server_id,
            "ServerName":state.server_name,
            "HasPassword":true, "HasConfiguredPassword":true, "EnableAutoLogin":false,
            "Policy":{"IsAdministrator":false, "EnableMediaPlayback":true,
                "EnableContentDeletion":false, "EnableContentDownloading":false,
                "EnableVideoPlaybackTranscoding":false, "EnableAudioPlaybackTranscoding":false}
        })
    }
}

pub(crate) type Caller = Arc<Context>;

pub(crate) struct Context {
    pub bridge: Shared,
    pub user: User,
    pub api: Api,
    pub params: HashMap<String, String>,
    pub route: HashMap<String, String>,
}

impl Context {
    pub fn profile(&self) -> String {
        self.user.id.to_string()
    }
    pub fn param(&self, key: &str) -> Option<&str> {
        self.params
            .get(key)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }
    pub fn item(&self) -> Result<Uuid> {
        ids::parse(self.route.get("item").ok_or(Failure::BadRequest)?)
    }
    pub fn check_user(&self, user: Option<&str>) -> Result<()> {
        if let Some(id) = user
            && ids::parse(id)? != self.user.id
        {
            return Err(Failure::Forbidden);
        }
        Ok(())
    }
}

async fn verified(api: &Api, selected: Option<Uuid>) -> Result<User> {
    let profiles = api
        .list_profiles(ListProfilesRequest::default())
        .await?
        .profiles;
    let mut matching = profiles.into_iter().filter(|p: &Profile| {
        selected.map_or(p.is_default, |id| {
            ids::parse(&p.profile_id).ok() == Some(id)
        })
    });
    let profile = matching.next().ok_or(Failure::Forbidden)?;
    if matching.next().is_some() {
        return Err(Failure::Upstream);
    }
    Ok(User {
        id: ids::parse(&profile.profile_id).map_err(|_| Failure::Upstream)?,
        name: profile.name,
    })
}

pub(crate) async fn login(
    State(bridge): State<Shared>,
    body: axum::body::Bytes,
) -> Result<Json<Value>> {
    let credentials =
        serde_json::from_slice::<Credentials>(&body).map_err(|_| Failure::BadRequest)?;
    let name = credentials.name.trim();
    let profile = if name.eq_ignore_ascii_case("default") || name.is_empty() {
        None
    } else {
        Some(ids::parse(name).map_err(|_| Failure::Unauthorized)?)
    };
    let api = bridge.api.authenticated(&credentials.password)?;
    let user = verified(&api, profile).await.map_err(|e| match e {
        Failure::Forbidden => Failure::Unauthorized,
        other => other,
    })?;
    let token = bridge.tickets.issue(
        Scope::Login,
        &Grant(user.id, credentials.password.clone()),
        None,
    )?;
    Ok(Json(json!({
        "User":user.dto(&bridge),
        "AccessToken":token,
        "ServerId":bridge.server_id,
        "SessionInfo":{"UserId":user.id.simple().to_string(),"UserName":user.name,"ServerId":bridge.server_id}
    })))
}

pub(crate) async fn logout(axum::Extension(ctx): axum::Extension<Caller>) -> Result<StatusCode> {
    ctx.api.logout(LogoutRequest::default()).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn read_query(query: Option<&str>) -> Result<HashMap<String, String>> {
    let mut params = HashMap::new();
    for (name, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        let key = name.to_ascii_lowercase();
        if let Some(old) = params.insert(key, value.to_string())
            && old != value
        {
            return Err(Failure::BadRequest);
        }
    }
    Ok(params)
}

// The legacy clients may repeat the same access ticket in a URL and header.
// Only the standard Bearer header may transport a raw Core access token.
fn authorization(
    headers: &HeaderMap,
    query: &mut HashMap<String, String>,
) -> Result<(bool, String)> {
    let mut received = None;
    let mut accept = |raw: bool, token: &str| -> Result<()> {
        if token.is_empty() || token.len() > 4608 {
            return Err(Failure::Unauthorized);
        }
        let next = (raw, token.to_owned());
        if received.as_ref().is_some_and(|existing| existing != &next) {
            return Err(Failure::Unauthorized);
        }
        received = Some(next);
        Ok(())
    };
    for key in ["apikey", "api_key"] {
        if let Some(token) = query.remove(key) {
            accept(false, &token)?;
        }
    }
    for name in [
        "x-emby-token",
        "x-mediabrowser-token",
        "authorization",
        "x-emby-authorization",
    ] {
        for header in headers.get_all(name) {
            let header = header.to_str().map_err(|_| Failure::Unauthorized)?.trim();
            if name.ends_with("-token") {
                accept(false, header)?;
                continue;
            }
            let (scheme, data) = header.split_once(' ').ok_or(Failure::Unauthorized)?;
            if name == "authorization" && scheme.eq_ignore_ascii_case("Bearer") {
                accept(true, data)?;
            } else if scheme.eq_ignore_ascii_case("MediaBrowser")
                || scheme.eq_ignore_ascii_case("Emby")
            {
                for field in data.split(',') {
                    if let Some((key, value)) = field.trim().split_once('=')
                        && key.trim().eq_ignore_ascii_case("Token")
                    {
                        accept(false, value.trim().trim_matches('"'))?;
                    }
                }
            } else {
                return Err(Failure::Unauthorized);
            }
        }
    }
    received.ok_or(Failure::Unauthorized)
}

pub(crate) async fn guard(
    State(bridge): State<Shared>,
    Path(route): Path<HashMap<String, String>>,
    mut request: Request,
    next: Next,
) -> Result<Response> {
    let mut params = read_query(request.uri().query())?;
    let (bearer, credential) = authorization(request.headers(), &mut params)?;
    let (api, selected) = if bearer {
        let selected = route
            .get("user")
            .or_else(|| params.get("userid"))
            .map(|s| ids::parse(s))
            .transpose()?;
        (bridge.api.authenticated(&credential)?, selected)
    } else {
        let grant: Grant = bridge
            .tickets
            .read(Scope::Login, &credential)
            .map_err(|_| Failure::Unauthorized)?;
        (bridge.api.authenticated(&grant.1)?, Some(grant.0))
    };
    let user = verified(&api, selected).await?;
    let context = Arc::new(Context {
        bridge,
        user,
        api,
        params,
        route,
    });
    context.check_user(context.route.get("user").map(String::as_str))?;
    context.check_user(context.param("userid"))?;
    context.check_user(context.param("user_id"))?;
    request.extensions_mut().insert(context);
    Ok(next.run(request).await)
}
