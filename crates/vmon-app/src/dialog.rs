//! ファイルを選ぶ窓。アプリの窓を親にして、同じ画面の手前に出す。
//!
//! 親を決めないと、別のモニターやほかの窓の後ろに出ることがあり、アプリが固まったように見える。

use eframe::wgpu::rwh::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle, WindowHandle};
use std::cell::Cell;

thread_local! {
    /// アプリの窓（起動したときに決める。窓を作らないテストでは空のまま）。
    static OWNER: Cell<Option<Owner>> = const { Cell::new(None) };
}

#[derive(Clone, Copy)]
struct Owner(RawWindowHandle, RawDisplayHandle);

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: アプリの窓は 1 つで、アプリが終わるまで閉じない。窓を選ぶ処理もその間にしか呼ばない。
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: 上と同じ。
        Ok(unsafe { DisplayHandle::borrow_raw(self.1) })
    }
}

/// 起動したときに、親にする窓を覚える。
pub fn set_owner(cc: &eframe::CreationContext<'_>) {
    if let (Ok(w), Ok(d)) = (cc.window_handle(), cc.display_handle()) {
        OWNER.set(Some(Owner(w.as_raw(), d.as_raw())));
    }
}

/// ファイルやフォルダーを選ぶ窓（どこから出すときも、これで作る）。
pub fn file_dialog() -> rfd::FileDialog {
    let d = rfd::FileDialog::new();
    match OWNER.get() {
        Some(o) => d.set_parent(&o),
        None => d,
    }
}
