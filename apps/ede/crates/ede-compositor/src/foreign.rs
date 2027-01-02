//! #AOS-15: `xdg_foreign`, versions 1 and 2: a client exports a window and
//! hands the handle to another program (the desktop portal), whose dialog
//! then belongs to that window ([`crate::dialogs`]). GTK 3 speaks version
//! 1, GTK 4 and Qt version 2; a handle works across both.
//!
//! Our own, not smithay's: that one has version 2 only, and a handle that
//! works for everyone. Here it works **on the desk it was made on** alone: a
//! window of an agent space never becomes the parent or the child of one of
//! the person's windows, nor of another space's. To anyone else a handle is
//! as unknown as a made-up one: `destroyed`.

use std::collections::HashMap;

use smithay::{
    reexports::{
        wayland_protocols::xdg::foreign::{zv1::server as v1, zv2::server as v2},
        wayland_server::{backend::ClientId, protocol::wl_surface::WlSurface, Client, DataInit, DisplayHandle, New, Resource},
    },
    utils::IsAlive,
    wayland::{
        compositor::with_states,
        shell::{is_toplevel_equivalent, is_valid_parent, xdg::XdgToplevelSurfaceData},
        Dispatch2, GlobalDispatch2,
    },
};

use crate::{
    desk::{desk_of_client, DeskId},
    state::Ede,
};

/// The windows clients handed out, by handle.
#[derive(Default)]
pub struct Foreign {
    exported: HashMap<String, Exported>,
}

struct Exported {
    window: WlSurface,
    desk: DeskId,
    imports: Vec<Import>,
}

/// One client's hold on an exported window, and the windows it made its dialogs.
struct Import {
    object: Imported,
    children: Vec<WlSurface>,
}

#[derive(PartialEq)]
enum Imported {
    V1(v1::zxdg_imported_v1::ZxdgImportedV1),
    V2(v2::zxdg_imported_v2::ZxdgImportedV2),
}

impl Imported {
    fn destroyed(&self) {
        match self {
            Imported::V1(object) => object.destroyed(),
            Imported::V2(object) => object.destroyed(),
        }
    }
}

/// The globals' data, and a bound exporter's or importer's.
pub struct ForeignGlobal;

/// An exported or imported object's data: its handle.
pub struct ForeignHandle(String);

/// Names `parent` (or nobody) as `child`'s; `false` = it can't be.
fn name_parent(child: &WlSurface, parent: Option<&WlSurface>) -> bool {
    if parent.is_some_and(|p| !is_valid_parent(child, p)) {
        return false;
    }
    with_states(child, |states| {
        if let Some(role) = states.data_map.get::<XdgToplevelSurfaceData>() {
            role.lock().unwrap().parent = parent.cloned();
        }
    });
    true
}

fn parent_named(child: &WlSurface) -> Option<WlSurface> {
    with_states(child, |states| states.data_map.get::<XdgToplevelSurfaceData>().and_then(|role| role.lock().unwrap().parent.clone()))
}

impl Ede {
    /// A handle for `surface`; one that works for nobody when it is no window.
    fn foreign_export(&mut self, client: &Client, surface: WlSurface) -> String {
        let handle = crate::ipc::new_token().as_str().to_string();
        if let Some(desk) = desk_of_client(client).filter(|_| is_toplevel_equivalent(&surface)) {
            self.foreign.exported.insert(handle.clone(), Exported { window: surface, desk, imports: Vec::new() });
        }
        handle
    }

    fn foreign_import(&mut self, client: &Client, handle: &str, object: Imported) {
        let desk = desk_of_client(client);
        match self.foreign.exported.get_mut(handle).filter(|e| Some(e.desk) == desk && e.window.alive()) {
            Some(exported) => exported.imports.push(Import { object, children: Vec::new() }),
            None => object.destroyed(),
        }
    }

    /// `child` becomes a dialog of the window `object` stands for; `false`
    /// = it can't be one. A surface that is no window yet becomes its
    /// dialog with its role ([`Self::foreign_adopt`]; GTK asks on realize).
    fn foreign_set_parent(&mut self, client: &Client, handle: &str, object: Imported, child: WlSurface) -> bool {
        let desk = desk_of_client(client);
        let Some(exported) = self.foreign.exported.get_mut(handle).filter(|e| Some(e.desk) == desk) else { return true };
        let window = exported.window.clone();
        if !exported.imports.iter().any(|i| i.object == object) {
            return true;
        }
        let has_role = is_toplevel_equivalent(&child);
        if has_role && !name_parent(&child, Some(&window)) {
            return false;
        }
        // One parent at a time: the last one named.
        for import in self.foreign.exported.values_mut().flat_map(|e| &mut e.imports) {
            import.children.retain(|c| *c != child && c.alive());
            if import.object == object {
                import.children.push(child.clone());
            }
        }
        if has_role {
            self.dialog_reparented(&child);
        }
        true
    }

    /// A new window that was named a dialog before it was one.
    pub(crate) fn foreign_adopt(&mut self, child: &WlSurface) {
        let parent = self.foreign.exported.values().find(|e| e.imports.iter().any(|i| i.children.contains(child))).map(|e| e.window.clone());
        if let Some(parent) = parent {
            name_parent(child, Some(&parent));
        }
    }

    /// The importer let go of the window: its dialogs stand alone.
    fn foreign_unimport(&mut self, handle: &str, object: &Imported) {
        let Some(exported) = self.foreign.exported.get_mut(handle) else { return };
        let Some(at) = exported.imports.iter().position(|i| i.object == *object) else { return };
        let (window, import) = (exported.window.clone(), exported.imports.remove(at));
        self.foreign_orphan(&window, import);
    }

    fn foreign_unexport(&mut self, handle: &str) {
        let Some(exported) = self.foreign.exported.remove(handle) else { return };
        for import in exported.imports {
            import.object.destroyed();
            self.foreign_orphan(&exported.window, import);
        }
    }

    /// The window `surface` is gone: so are its handles.
    pub(crate) fn foreign_gone(&mut self, surface: &WlSurface) {
        let handles: Vec<String> = self.foreign.exported.iter().filter(|(_, e)| e.window == *surface).map(|(h, _)| h.clone()).collect();
        for handle in handles {
            self.foreign_unexport(&handle);
        }
    }

    fn foreign_orphan(&mut self, window: &WlSurface, import: Import) {
        for child in import.children.iter().filter(|c| c.alive()) {
            // It may have named another one itself since.
            if parent_named(child).as_ref() == Some(window) {
                name_parent(child, None);
                self.dialog_reparented(child);
            }
        }
    }
}

/// Both versions say the same with other names.
macro_rules! version {
    ($version:ident, $imported:ident, $exporter_mod:ident::$exporter:ident::$export:ident, $importer_mod:ident::$importer:ident::$import:ident, $exported_mod:ident::$exported_if:ident, $imported_mod:ident::$imported_if:ident, $not_a_window:expr, $no_parent:expr) => {
        impl GlobalDispatch2<$version::$exporter_mod::$exporter, Ede> for ForeignGlobal {
            fn bind(&self, _state: &mut Ede, _handle: &DisplayHandle, _client: &Client, resource: New<$version::$exporter_mod::$exporter>, data_init: &mut DataInit<'_, Ede>) {
                data_init.init(resource, ForeignGlobal);
            }
        }

        impl GlobalDispatch2<$version::$importer_mod::$importer, Ede> for ForeignGlobal {
            fn bind(&self, _state: &mut Ede, _handle: &DisplayHandle, _client: &Client, resource: New<$version::$importer_mod::$importer>, data_init: &mut DataInit<'_, Ede>) {
                data_init.init(resource, ForeignGlobal);
            }
        }

        impl Dispatch2<$version::$exporter_mod::$exporter, Ede> for ForeignGlobal {
            fn request(&self, state: &mut Ede, client: &Client, resource: &$version::$exporter_mod::$exporter, request: $version::$exporter_mod::Request, _dh: &DisplayHandle, data_init: &mut DataInit<'_, Ede>) {
                if let $version::$exporter_mod::Request::$export { id, surface } = request {
                    let refuse: Option<fn(&$version::$exporter_mod::$exporter)> = $not_a_window;
                    if let Some(refuse) = refuse.filter(|_| !is_toplevel_equivalent(&surface)) {
                        return refuse(resource);
                    }
                    let handle = state.foreign_export(client, surface);
                    data_init.init(id, ForeignHandle(handle.clone())).handle(handle);
                }
            }
        }

        impl Dispatch2<$version::$exported_mod::$exported_if, Ede> for ForeignHandle {
            fn request(&self, _state: &mut Ede, _client: &Client, _resource: &$version::$exported_mod::$exported_if, _request: $version::$exported_mod::Request, _dh: &DisplayHandle, _data_init: &mut DataInit<'_, Ede>) {}

            fn destroyed(&self, state: &mut Ede, _client: ClientId, _resource: &$version::$exported_mod::$exported_if) {
                state.foreign_unexport(&self.0);
            }
        }

        impl Dispatch2<$version::$importer_mod::$importer, Ede> for ForeignGlobal {
            fn request(&self, state: &mut Ede, client: &Client, _resource: &$version::$importer_mod::$importer, request: $version::$importer_mod::Request, _dh: &DisplayHandle, data_init: &mut DataInit<'_, Ede>) {
                if let $version::$importer_mod::Request::$import { id, handle } = request {
                    let object = data_init.init(id, ForeignHandle(handle.clone()));
                    state.foreign_import(client, &handle, Imported::$imported(object));
                }
            }
        }

        impl Dispatch2<$version::$imported_mod::$imported_if, Ede> for ForeignHandle {
            fn request(&self, state: &mut Ede, client: &Client, resource: &$version::$imported_mod::$imported_if, request: $version::$imported_mod::Request, _dh: &DisplayHandle, _data_init: &mut DataInit<'_, Ede>) {
                if let $version::$imported_mod::Request::SetParentOf { surface } = request {
                    if !state.foreign_set_parent(client, &self.0, Imported::$imported(resource.clone()), surface) {
                        let refuse: Option<fn(&$version::$imported_mod::$imported_if)> = $no_parent;
                        if let Some(refuse) = refuse {
                            refuse(resource);
                        }
                    }
                }
            }

            fn destroyed(&self, state: &mut Ede, _client: ClientId, resource: &$version::$imported_mod::$imported_if) {
                state.foreign_unimport(&self.0, &Imported::$imported(resource.clone()));
            }
        }
    };
}

// Version 1 has no errors to send: a wrong surface changes nothing.
version!(
    v1,
    V1,
    zxdg_exporter_v1::ZxdgExporterV1::Export,
    zxdg_importer_v1::ZxdgImporterV1::Import,
    zxdg_exported_v1::ZxdgExportedV1,
    zxdg_imported_v1::ZxdgImportedV1,
    None,
    None
);
version!(
    v2,
    V2,
    zxdg_exporter_v2::ZxdgExporterV2::ExportToplevel,
    zxdg_importer_v2::ZxdgImporterV2::ImportToplevel,
    zxdg_exported_v2::ZxdgExportedV2,
    zxdg_imported_v2::ZxdgImportedV2,
    Some(|exporter| exporter.post_error(v2::zxdg_exporter_v2::Error::InvalidSurface, "only a window can be exported")),
    Some(|imported| imported.post_error(v2::zxdg_imported_v2::Error::InvalidSurface, "this window can't be its own dialog"))
);

/// Announces both versions to every desk ([`Ede::new`]): an agent's apps
/// open dialogs over their own windows too.
pub fn create_globals(dh: &DisplayHandle) {
    dh.create_global::<Ede, v1::zxdg_exporter_v1::ZxdgExporterV1, _>(1, ForeignGlobal);
    dh.create_global::<Ede, v1::zxdg_importer_v1::ZxdgImporterV1, _>(1, ForeignGlobal);
    dh.create_global::<Ede, v2::zxdg_exporter_v2::ZxdgExporterV2, _>(1, ForeignGlobal);
    dh.create_global::<Ede, v2::zxdg_importer_v2::ZxdgImporterV2, _>(1, ForeignGlobal);
}
