// SPDX-License-Identifier: LGPL-3.0-only
//! Microsoft → Xbox Live → XSTS → Minecraft.

use anyhow::{Context, Result, anyhow, bail};
use oauth2::basic::{BasicClient, BasicTokenResponse};
use oauth2::{
    AuthType, ClientId, DeviceAuthorizationUrl, HttpRequest, HttpResponse, RefreshToken, Scope,
    StandardDeviceAuthorizationResponse, TokenResponse, TokenUrl,
};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Account, AccountKind, Tokens, now};

const DEVICE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const XBL_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const MC_LOGIN_URL: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";

/// Lo que la persona escribe en la web de Microsoft.
#[derive(Clone, Serialize)]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
}

async fn send(http: Client, request: HttpRequest) -> Result<HttpResponse, reqwest::Error> {
    let response = http.execute(request.try_into()?).await?;
    let (status, headers) = (response.status(), response.headers().clone());
    let mut result = HttpResponse::new(response.bytes().await?.to_vec());
    *result.status_mut() = status;
    *result.headers_mut() = headers;
    Ok(result)
}

macro_rules! oauth_client {
    ($client_id:expr) => {
        BasicClient::new(ClientId::new($client_id.to_owned()))
            .set_auth_type(AuthType::RequestBody)
            .set_device_authorization_url(DeviceAuthorizationUrl::new(DEVICE_URL.into())?)
            .set_token_uri(TokenUrl::new(TOKEN_URL.into())?)
    };
}

pub async fn login(
    http: &Client,
    client_id: &str,
    on_code: impl FnOnce(DeviceCode),
) -> Result<(Account, Tokens)> {
    let oauth = oauth_client!(client_id);
    let call = |request| send(http.clone(), request);
    let details: StandardDeviceAuthorizationResponse = oauth
        .exchange_device_code()
        .add_scope(Scope::new("XboxLive.signin".into()))
        .add_scope(Scope::new("offline_access".into()))
        .request_async(&call)
        .await
        .map_err(|e| anyhow!("Microsoft no ha dado un código de acceso: {e}"))?;
    on_code(DeviceCode {
        user_code: details.user_code().secret().clone(),
        verification_uri: details.verification_uri().to_string(),
    });
    let token = oauth
        .exchange_device_access_token(&details)
        .request_async(&call, tokio::time::sleep, None)
        .await
        .map_err(|e| anyhow!("no se ha completado el acceso con Microsoft: {e}"))?;
    minecraft_session(http, token).await
}

pub async fn refresh(http: &Client, client_id: &str, token: String) -> Result<(Account, Tokens)> {
    let oauth = oauth_client!(client_id);
    let call = |request| send(http.clone(), request);
    let old = RefreshToken::new(token);
    let token = oauth
        .exchange_refresh_token(&old)
        .request_async(&call)
        .await
        .map_err(|e| anyhow!("no se pudo renovar la sesión; vuelve a entrar: {e}"))?;
    let (account, mut tokens) = minecraft_session(http, token).await?;
    // Microsoft puede no enviar uno nuevo: entonces el anterior sigue valiendo.
    tokens.refresh.get_or_insert_with(|| old.secret().clone());
    Ok((account, tokens))
}

#[derive(Deserialize)]
struct XboxToken {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    claims: Value,
}

#[derive(Deserialize)]
struct MinecraftToken {
    access_token: String,
    expires_in: u64,
}

#[derive(Deserialize)]
struct MinecraftProfile {
    id: Uuid,
    name: String,
}

async fn minecraft_session(http: &Client, token: BasicTokenResponse) -> Result<(Account, Tokens)> {
    let xbl: XboxToken = http
        .post(XBL_URL)
        .json(&json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={}", token.access_token().secret()),
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
        }))
        .send()
        .await?
        .error_for_status()
        .context("Xbox Live ha rechazado el acceso")?
        .json()
        .await?;

    let response = http
        .post(XSTS_URL)
        .json(&json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbl.token] },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT",
        }))
        .send()
        .await?;
    if response.status() == StatusCode::UNAUTHORIZED {
        let body: Value = response.json().await.unwrap_or_default();
        bail!(xsts_error(body["XErr"].as_u64()));
    }
    let xsts: XboxToken = response.error_for_status()?.json().await?;
    let hash = xsts.claims["xui"][0]["uhs"]
        .as_str()
        .context("respuesta de Xbox Live incompleta")?;

    let response = http
        .post(MC_LOGIN_URL)
        .json(&json!({ "identityToken": format!("XBL3.0 x={hash};{}", xsts.token) }))
        .send()
        .await?;
    if response.status() == StatusCode::FORBIDDEN {
        bail!("tu microsoft_client_id no tiene acceso a la API de Minecraft");
    }
    let minecraft: MinecraftToken = response.error_for_status()?.json().await?;

    let response = http
        .get(MC_PROFILE_URL)
        .bearer_auth(&minecraft.access_token)
        .send()
        .await?;
    if response.status() == StatusCode::NOT_FOUND {
        bail!("esta cuenta no tiene Minecraft: Java Edition o aún no ha elegido nombre");
    }
    let profile: MinecraftProfile = response.error_for_status()?.json().await?;

    Ok((
        Account {
            kind: AccountKind::Microsoft,
            username: profile.name,
            uuid: profile.id,
        },
        Tokens {
            access: minecraft.access_token,
            refresh: token.refresh_token().map(|t| t.secret().clone()),
            expires_at: now() + minecraft.expires_in,
        },
    ))
}

fn xsts_error(code: Option<u64>) -> &'static str {
    match code {
        Some(2148916233) => "la cuenta no tiene perfil de Xbox; entra una vez en minecraft.net",
        Some(2148916235) => "Xbox Live no está disponible en tu país",
        Some(2148916236 | 2148916237) => "un adulto tiene que verificar la cuenta",
        Some(2148916238) => "es una cuenta infantil: un adulto debe añadirla a una familia",
        _ => "Xbox Live ha rechazado la cuenta",
    }
}
