//! Files and folders as the Shell sees them, for the context menu (shell_menu.rs), dragging and
//! the clipboard (dragdrop.rs). The items may lie in different folders. Needs a thread with COM.

use windows::core::{Interface, GUID, PCWSTR};
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{BHID_DataObject, SHCreateShellItemArrayFromIDLists, SHParseDisplayName};

/// An item id list from SHParseDisplayName, freed on drop.
pub struct Pidl(pub *mut ITEMIDLIST);

impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0 as *const _)) }
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn parse(path: &str) -> Result<Pidl, String> {
    let w = wide(path);
    let mut pidl = std::ptr::null_mut();
    unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None) }.map_err(|e| format!("{path}: {}", e.message()))?;
    Ok(Pidl(pidl))
}

/// The object `handler` (BHID_…) that stands for all of `pidls` together.
pub fn bind<T: Interface>(pidls: &[Pidl], handler: &GUID) -> Result<T, String> {
    let list: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| p.0 as *const _).collect();
    unsafe { SHCreateShellItemArrayFromIDLists(&list).and_then(|items| items.BindToHandler(None, handler)) }.map_err(|e| e.message())
}

/// What Explorer would drag or put on the clipboard for `paths`.
pub fn data_object(paths: &[String]) -> Result<IDataObject, String> {
    let pidls = paths.iter().map(|p| parse(p)).collect::<Result<Vec<_>, _>>()?;
    bind(&pidls, &BHID_DataObject)
}
