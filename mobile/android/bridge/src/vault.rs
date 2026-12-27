//! The credential store of the mail code, kept by `app.waftmail.core.Vault`.

use jni::errors::Error;
use jni::objects::{JByteArray, JString, JValue};
use jni::{jni_sig, jni_str, Env};
use waftmail_keychain::Vault;

use crate::{App, APP};

pub struct AppVault;

impl Vault for AppVault {
    fn save(&self, name: &str, secret: &[u8]) -> Result<(), String> {
        call(|env, app| {
            let name = JString::new(env, name)?;
            let secret = env.byte_array_from_slice(secret)?;
            let args = [JValue::Object(&name), JValue::Object(&secret)];
            env.call_static_method(&app.vault, jni_str!("save"), jni_sig!("(Ljava/lang/String;[B)V"), &args)?.v()
        })
    }

    fn load(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        call(|env, app| {
            let name = JString::new(env, name)?;
            let secret = env
                .call_static_method(&app.vault, jni_str!("load"), jni_sig!("(Ljava/lang/String;)[B"), &[JValue::Object(&name)])?
                .l()?;
            if secret.is_null() {
                return Ok(None);
            }
            let secret = env.cast_local::<JByteArray>(secret)?;
            env.convert_byte_array(&secret).map(Some)
        })
    }

    fn delete(&self, name: &str) -> Result<bool, String> {
        call(|env, app| {
            let name = JString::new(env, name)?;
            env.call_static_method(&app.vault, jni_str!("delete"), jni_sig!("(Ljava/lang/String;)Z"), &[JValue::Object(&name)])?.z()
        })
    }
}

/// An exception of the vault is why the call failed.
fn call<T>(work: impl FnOnce(&mut Env, &App) -> Result<T, Error>) -> Result<T, String> {
    let app = APP.get().ok_or("not started")?;
    app.vm.attach_current_thread(|env| work(env, app)).map_err(|error| error.to_string())
}
