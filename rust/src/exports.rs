//! The DLL's surface: one named export that hands the cave the [`ApiTable`],
//! and the table's slots. Every slot:
//!
//! * takes the state lock (the hooks may be reached from more than one
//!   thread: rendering, and the settings reload on zone-in);
//! * runs under `catch_unwind`, because a panic must never unwind into the
//!   game. The first panic disables every feature until the plugin is
//!   reloaded and reports itself to the console once;
//! * performs a requested settings save *after* releasing the lock, because
//!   the stock save calls straight back into `save_global`.

use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::null;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use crate::api::{ApiTable, API_VERSION};
use crate::engine::{self, Glue, RealHost, RealMem};
use crate::host::{Diag, Host};
use crate::msvc::{read_string, read_tokens};
use crate::overlay::Overlay;
use crate::{stock, xml};

struct State {
    base: u32,
    overlay: Overlay,
    glue: Glue,
    /// Why `glue.stock` is None, for the one-line report.
    stock_err: String,
}

impl State {
    /// Resolve the stock routines in the plugin image loaded at `base`
    /// (`stock::resolve`); with none resolved every hook behaves as stock.
    fn new(base: u32) -> State {
        let mut glue = Glue::default();
        let stock_err = if base == 0 {
            "ffxidb_rs was not initialised by the shim".to_string()
        } else {
            match stock::resolve(base, &engine::image_copy(base)) {
                Ok(r) => {
                    glue.stock = Some(r);
                    String::new()
                }
                Err(e) => e,
            }
        };
        State {
            base,
            overlay: Overlay::default(),
            glue,
            stock_err,
        }
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Set after a panic: every slot then returns its fallback at once.
static DISABLED: AtomicBool = AtomicBool::new(false);
/// The last plugin object seen, for the failure report (some slots carry none).
static LAST_THIS: AtomicU32 = AtomicU32::new(0);
/// Set once the unresolved-build report has been printed.
static UNRESOLVED_REPORTED: AtomicBool = AtomicBool::new(false);

static API: ApiTable = ApiTable {
    init,
    apply_settings,
    command,
    map_loaded,
    sprite_texture,
    render,
    unload,
    load_element,
    save_global,
    map_gate,
    mouse,
    pan,
    key,
    hover,
};

/// `ffxidb_rs_api(version)` -> the table, or null on a version mismatch.
/// cdecl, so the export name is undecorated (`ffxidb_rs_api`).
#[no_mangle]
pub extern "C" fn ffxidb_rs_api(version: u32) -> *const ApiTable {
    if version == API_VERSION {
        &API
    } else {
        null()
    }
}

/// Run `f` with the overlay and a host for `this`; `fallback` on panic or
/// when disabled, and (unless `needs_stock` is false: the slot calls no
/// stock routine) when the stock routines did not resolve in this plugin
/// build, which is reported to the chat log once.
fn with_state<R>(this: u32, fallback: R, f: impl FnOnce(&mut Overlay, &mut RealHost) -> R) -> R {
    with_state_opt(this, fallback, true, f)
}

fn with_state_opt<R>(
    this: u32,
    fallback: R,
    needs_stock: bool,
    f: impl FnOnce(&mut Overlay, &mut RealHost) -> R,
) -> R {
    if DISABLED.load(Ordering::Relaxed) {
        return fallback;
    }
    if this != 0 {
        LAST_THIS.store(this, Ordering::Relaxed);
    }
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let (result, save, save_all) = {
            let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
            let st = guard.get_or_insert_with(|| State::new(0));
            if needs_stock && st.glue.stock.is_none() {
                if this != 0 && !UNRESOLVED_REPORTED.swap(true, Ordering::Relaxed) {
                    engine::print_raw(
                        this,
                        &format!(
                            "FFXIDB: ffxidb_rs: {}; patch features are off.",
                            st.stock_err
                        ),
                    );
                }
                return None;
            }
            let save_all = st.glue.stock.map_or(0, |r| r.save_all);
            let State {
                base,
                overlay,
                glue,
                ..
            } = &mut *st;
            let mut host = RealHost::new(this, *base, glue);
            let r = f(overlay, &mut host);
            (r, host.save_requested, save_all)
        }; // lock released here
        if save && this != 0 && save_all != 0 {
            engine::save_all_raw(this, save_all); // re-enters via save_global
        }
        Some(result)
    }));
    match outcome {
        Ok(Some(r)) => r,
        Ok(None) => fallback,
        Err(e) => {
            DISABLED.store(true, Ordering::Relaxed);
            report_panic(e);
            fallback
        }
    }
}

fn report_panic(e: Box<dyn Any + Send>) {
    let msg = e
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| e.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".into());
    let this = LAST_THIS.load(Ordering::Relaxed);
    if this != 0 {
        let _ = catch_unwind(|| {
            engine::print_raw(
                this,
                &format!(
                    "FFXIDB: ffxidb_rs failed ({msg}); patch features are off until //load ffxidb."
                ),
            )
        });
    }
}

extern "system" fn init(base: u32) {
    // A fresh state per (re)load of the patched plugin: `//load ffxidb` maps
    // FFXIDB.dll again (possibly elsewhere) while this DLL stays resident.
    let _ = catch_unwind(|| {
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(State::new(base));
    });
    DISABLED.store(false, Ordering::Relaxed);
    UNRESOLVED_REPORTED.store(false, Ordering::Relaxed);
}

extern "system" fn apply_settings(this: u32) {
    with_state(this, (), |ov, host| ov.apply_settings(host));
}

extern "system" fn command(this: u32, tokens: u32, count: u32) -> u32 {
    with_state(this, 0, |ov, host| {
        let toks = read_tokens(&RealMem, tokens, count);
        ov.handle_command(host, &toks) as u32
    })
}

extern "system" fn map_loaded(this: u32) {
    with_state(this, (), |ov, host| {
        host.build_sprites();
        host.create_element();
        host.el_apply_style(&ov.style());
    });
}

extern "system" fn sprite_texture(this: u32, which: u32) -> u32 {
    let stock = engine::stock_texture(this, which);
    with_state(this, stock, |ov, host| {
        ov.frame_bind(host, which);
        if ov.full.on {
            host.full_map_blend(which);
        }
        host.texture_override(which, ov.full.on).unwrap_or(stock)
    })
}

extern "system" fn render(this: u32) {
    with_state(this, (), |ov, host| ov.render(host));
}

/// The shim FreeLibrary's this DLL right after this returns, so everything
/// that reaches outside the process state (the overlay element, the sprites,
/// the watch log's file handle) is released here; nothing may keep a pointer
/// into this DLL afterwards.
///
/// OnUnload is a virtual override, so `this` here is the plugin object, not
/// the minimap state every other hook passes (`PLUGIN_TO_MINIMAP` bytes in).
/// A first version used it as the state: with the full map on, restoring the
/// saved view wrote floats over the plugin object's vtable and core pointer
/// and the next read through them crashed the game (2026-10-29).
extern "system" fn unload(plugin: u32) {
    let this = plugin.wrapping_add(crate::offsets::this::PLUGIN_TO_MINIMAP);
    with_state(this, (), |ov, host| {
        ov.full_exit(host);
        host.pad_unhook();
        host.delete_element();
        host.release_sprites();
        host.diagnostic(Diag::WatchStop, &Overlay::default());
    });
}

/// Reads the element through plain memory only, so it runs in an
/// unrecognised plugin build too (the smoke test relies on that).
extern "system" fn load_element(elem: u32) -> u32 {
    with_state_opt(0, 0, false, |ov, _| {
        xml::load_element(
            &RealMem,
            elem,
            &mut ov.coords,
            &mut ov.track,
            &mut ov.icons,
            &mut ov.full_cfg,
        ) as u32
    })
}

extern "system" fn save_global(global: u32) {
    with_state(0, (), |ov, host| {
        host.save_blocks(global, &ov.coords, &ov.track, &ov.icons, &ov.full_cfg)
    });
}

extern "system" fn map_gate(this: u32) -> u32 {
    with_state(this, 0, |ov, host| ov.map_gate(host) as u32)
}

extern "system" fn mouse(this: u32, kind: u32, delta: u32, flag: u32, x: u32, y: u32) -> u32 {
    with_state(this, 0, |ov, host| {
        ov.mouse(
            host,
            kind,
            delta as i32,
            flag,
            (f32::from_bits(x), f32::from_bits(y)),
        ) as u32
    })
}

extern "system" fn pan(this: u32) {
    with_state(this, (), |ov, host| ov.pan(host));
}

/// The dot drawer found the pointer on an entity's dot: `name` is the
/// entity's name, a `std::string` on the drawer's stack.
extern "system" fn hover(this: u32, name: u32) -> u32 {
    with_state(this, 0, |ov, _host| {
        let name = String::from_utf8_lossy(&read_string(&RealMem, name)).into_owned();
        ov.hover_entity(&name) as u32
    })
}

/// OnKey is a virtual override like OnUnload: `this` is the plugin object.
extern "system" fn key(plugin: u32, key: u32, flags: u32, blocked: u32) -> u32 {
    let this = plugin.wrapping_add(crate::offsets::this::PLUGIN_TO_MINIMAP);
    with_state(this, 0, |ov, host| ov.key(host, key, flags, blocked) as u32)
}
