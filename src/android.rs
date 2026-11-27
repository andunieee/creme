//! Bridge from Kotlin callbacks to the Freya renderer thread.

use std::sync::OnceLock;

use freya::prelude::{GlobalContexts, LaunchProxy, RendererContext};
use freya_winit::renderer::NativeEvent;
use jni::{JavaVM, jni_sig, jni_str, objects::JObject};
use winit::{event_loop::EventLoopProxy, platform::android::activity::AndroidApp};

static PROXY: OnceLock<EventLoopProxy<NativeEvent>> = OnceLock::new();

pub fn install_proxy(proxy: EventLoopProxy<NativeEvent>) {
    let _ = PROXY.set(proxy);
}

/// Runs `callback` on the renderer thread, where Freya state can be mutated.
pub fn post_to_ui(callback: impl FnOnce(&mut RendererContext) + 'static) {
    if let Some(proxy) = PROXY.get() {
        let _ = LaunchProxy(proxy.clone()).post_callback(callback);
    }
}

/// Opens `url` in the app the system picks for it.
pub fn open_url(url: &str) {
    let Some(app) = GlobalContexts::get().try_get_context::<AndroidApp>() else {
        return;
    };
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut _) };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr() as *mut _) };
        let url = env.new_string(url)?;
        env.call_method(
            &activity,
            jni_str!("openUrl"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[(&url).into()],
        )?;
        Ok(())
    });
}
