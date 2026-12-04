//! 工资单：记录每月工资、五险一金、扣税与到手，并按滚动区间合计。

use cpui::{Bitmap, Locale, Options};
use payroll::app::Payroll;
use payroll::icon;

fn main() -> Result<(), cpui::Error> {
    // Windows and Linux take the window icon from here; macOS uses the icon of the app
    // bundle that scripts/bundle-macos.sh assembles from the same drawing.
    let edge = icon::SIZE;
    let bitmap =
        Bitmap::from_rgba(edge, edge, icon::rgba(edge)).expect("the icon is edge × edge pixels");

    let options = Options::new("工资单")
        .size(1080, 780)
        .min_size(900, 620)
        .locale(Locale::zh_cn())
        .icon(bitmap);
    cpui::run(options, Payroll::new())
}
