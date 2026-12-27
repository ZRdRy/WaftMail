//! Waft's mail code for the Android app: the three functions of mobile/ios/Bridge, as the native
//! methods of `app.waftmail.core.Native`. JSON crosses as UTF-8 bytes; what the mail code answers
//! or reports goes back through `Native.receive`, on its own threads.

use std::ffi::{CStr, CString};
use std::sync::OnceLock;

use jni::errors::{Error, ThrowRuntimeExAndDefault};
use jni::objects::{Global, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong};
use jni::{jni_sig, jni_str, Env, EnvUnowned, JavaVM};

mod vault;

/// The parts of the app the mail code calls. Its threads could not find the classes by name.
struct App {
    vm: JavaVM,
    native: Global<JClass<'static>>,
    vault: Global<JClass<'static>>,
}

static APP: OnceLock<App> = OnceLock::new();

/// Opens the mailbox. Returns null, or why it could not be opened, as JSON.
#[no_mangle]
pub extern "system" fn Java_app_waftmail_core_Native_start<'a>(
    mut env: EnvUnowned<'a>,
    native: JClass<'a>,
    context: JObject<'a>,
    options: JByteArray<'a>,
) -> JByteArray<'a> {
    env.with_env(|env| {
        if APP.get().is_none() {
            connect(env, &native, &context)?;
        }
        let options = CString::new(env.convert_byte_array(&options)?).unwrap_or_default();
        // SAFETY: `options` outlives the call, and what comes back is released with `waft_free`.
        unsafe {
            let issue = waft_core::waft_start(options.as_ptr(), Some(receive));
            if issue.is_null() {
                return Ok(JByteArray::null());
            }
            let text = env.byte_array_from_slice(CStr::from_ptr(issue).to_bytes());
            waft_core::waft_free(issue);
            text
        }
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// Runs `method`; its answer arrives at `Native.receive` under `id`.
#[no_mangle]
pub extern "system" fn Java_app_waftmail_core_Native_call<'a>(
    mut env: EnvUnowned<'a>,
    _: JClass<'a>,
    id: jlong,
    method: JString<'a>,
    params: JByteArray<'a>,
) {
    env.with_env(|env| {
        let method = CString::new(method.try_to_string(env)?).unwrap_or_default();
        let params = env.convert_byte_array(&params)?;
        // SAFETY: both outlive the call, which copies them.
        unsafe { waft_core::waft_call(id as u64, method.as_ptr(), params.as_ptr(), params.len()) };
        Ok::<_, Error>(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

fn connect(env: &mut Env, native: &JClass, context: &JObject) -> Result<(), Error> {
    let vm = env.get_java_vm()?;
    // The lookups read the name servers of the network from the system, through the app's context,
    // which stays for as long as the process does.
    let context = env.new_global_ref(context)?.into_raw();
    // SAFETY: both are valid for the life of the process, and `APP` is filled only once.
    unsafe { ndk_context::initialize_android_context(vm.get_raw().cast(), context.cast()) };
    let vault = env.find_class(jni_str!("app/waftmail/core/Vault"))?;
    let app = App { vm, native: env.new_global_ref(native)?, vault: env.new_global_ref(vault)? };
    if APP.set(app).is_ok() {
        waftmail_keychain::set_vault(vault::AppVault);
    }
    Ok(())
}

/// The listener of the mail code (`waft_listener`).
extern "C" fn receive(kind: i32, id: u64, json: *const u8, length: usize) {
    let Some(app) = APP.get() else { return };
    // SAFETY: the bytes are readable for as long as this call takes.
    let json = unsafe { std::slice::from_raw_parts(json, length) };
    // The thread stays attached until it ends: attaching for every answer takes longer than most answers.
    let _ = app.vm.attach_current_thread(|env| {
        let json = env.byte_array_from_slice(json)?;
        let args = [JValue::Int(kind as jint), JValue::Long(id as jlong), JValue::Object(&json)];
        env.call_static_method(&app.native, jni_str!("receive"), jni_sig!("(IJ[B)V"), &args)?;
        Ok::<_, Error>(())
    });
}
