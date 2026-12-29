// SPDX-License-Identifier: LGPL-3.0-only

use std::ffi::c_void;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::jint;
use jni::{JNIEnv, NativeMethod};
use tauri::{AppHandle, Manager};

pub fn launch(app: &AppHandle, class: &str, request_json: String) -> Result<()> {
    on_activity(app, class, move |env, activity, class| {
        let native = |name: &str, sig: &str, fn_ptr: *mut c_void| NativeMethod {
            name: name.into(),
            sig: sig.into(),
            fn_ptr,
        };
        env.register_native_methods(
            class,
            &[
                native("onGameStarted", "()V", started as *mut c_void),
                native("onGameStopped", "(I)V", stopped as *mut c_void),
                native(
                    "onGameCrashed",
                    "(Ljava/lang/String;)V",
                    crashed as *mut c_void,
                ),
            ],
        )?;
        let json = env.new_string(request_json)?;
        env.call_static_method(
            class,
            "launch",
            "(Landroid/app/Activity;Ljava/lang/String;)V",
            &[JValue::Object(activity), JValue::Object(&json)],
        )?;
        Ok(())
    })
}

pub fn stop(app: &AppHandle, class: &str) -> Result<()> {
    on_activity(app, class, |env, activity, class| {
        env.call_static_method(
            class,
            "stop",
            "(Landroid/app/Activity;)V",
            &[JValue::Object(activity)],
        )?;
        Ok(())
    })
}

pub fn install_update(app: &AppHandle, class: &str, apk: String) -> Result<()> {
    on_activity(app, class, move |env, activity, class| {
        env.register_native_methods(
            class,
            &[NativeMethod {
                name: "onUpdateFailed".into(),
                sig: "(Ljava/lang/String;)V".into(),
                fn_ptr: update_failed as *mut c_void,
            }],
        )?;
        let apk = env.new_string(apk)?;
        env.call_static_method(
            class,
            "install",
            "(Landroid/app/Activity;Ljava/lang/String;)V",
            &[JValue::Object(activity), JValue::Object(&apk)],
        )?;
        Ok(())
    })
}

/// Abre el navegador de las gafas.
pub fn open_url(app: &AppHandle, url: &str) -> Result<()> {
    let url = url.to_owned();
    on_activity(app, "android.net.Uri", move |env, activity, uri_class| {
        let url = env.new_string(url)?;
        let uri = env
            .call_static_method(
                uri_class,
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(&url)],
            )?
            .l()?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let intent = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;Landroid/net/Uri;)V",
            &[JValue::Object(&action), JValue::Object(&uri)],
        )?;
        env.call_method(
            activity,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )?;
        Ok(())
    })
}

/// Ejecuta `action` en el hilo de la actividad y espera el resultado.
fn on_activity<F>(app: &AppHandle, class: &str, action: F) -> Result<()>
where
    F: FnOnce(&mut JNIEnv, &JObject, &JClass) -> jni::errors::Result<()> + Send + 'static,
{
    let window = app
        .get_webview_window("main")
        .context("no hay ventana principal")?;
    let (tx, rx) = mpsc::channel();
    let class = class.to_owned();
    window.with_webview(move |webview| {
        webview.jni_handle().exec(move |env, activity, _webview| {
            let result = load_class(env, activity, &class)
                .map_err(|e| {
                    describe(env, e).context(format!("Pojlib no está incluido: falta {class}"))
                })
                .and_then(|class| action(env, activity, &class).map_err(|e| describe(env, e)));
            let _ = tx.send(result);
        });
    })?;
    rx.recv_timeout(Duration::from_secs(15))
        .context("Android no ha respondido")?
}

/// El cargador del sistema no ve las clases de la app: hay que usar el de la actividad.
fn load_class<'a>(
    env: &mut JNIEnv<'a>,
    activity: &JObject,
    name: &str,
) -> jni::errors::Result<JClass<'a>> {
    let activity_class = env.get_object_class(activity)?;
    let loader = env
        .call_method(
            &activity_class,
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )?
        .l()?;
    let name = env.new_string(name)?;
    let class = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )?
        .l()?;
    Ok(class.into())
}

/// Convierte la excepción de Java en texto y la limpia: si quedara pendiente,
/// Android cerraría la app en la siguiente llamada.
fn describe(env: &mut JNIEnv, error: jni::errors::Error) -> anyhow::Error {
    let Ok(exception) = env.exception_occurred() else {
        return error.into();
    };
    let _ = env.exception_clear();
    if exception.is_null() {
        return error.into();
    }
    let text = env
        .call_method(&exception, "toString", "()Ljava/lang/String;", &[])
        .and_then(|v| v.l())
        .and_then(|o| env.get_string(&JString::from(o)).map(String::from));
    let _ = env.exception_clear();
    text.map_or_else(|_| error.into(), |text| anyhow!(text))
}

extern "system" fn started(_env: JNIEnv, _class: JClass) {
    super::on_game_started();
}

extern "system" fn stopped(_env: JNIEnv, _class: JClass, code: jint) {
    super::on_game_stopped(code);
}

extern "system" fn crashed(mut env: JNIEnv, _class: JClass, reason: JString) {
    super::on_game_crashed(text(&mut env, &reason));
}

extern "system" fn update_failed(mut env: JNIEnv, _class: JClass, reason: JString) {
    super::on_update_failed(text(&mut env, &reason));
}

fn text(env: &mut JNIEnv, reason: &JString) -> String {
    env.get_string(reason)
        .map_or_else(|_| "motivo desconocido".into(), String::from)
}
