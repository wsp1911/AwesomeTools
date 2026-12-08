//! 仓库管家：批量管理本地克隆并按组快进。

use cpui::{Bitmap, Locale, Options};
use repoman::app::RepoMan;
use repoman::icon;

fn main() -> Result<(), cpui::Error> {
    // Windows and Linux take the window icon from here; macOS uses the icon of the app
    // bundle that scripts/bundle-macos.sh assembles from the same drawing.
    let edge = icon::SIZE;
    let bitmap =
        Bitmap::from_rgba(edge, edge, icon::rgba(edge)).expect("the icon is edge × edge pixels");

    let options = Options::new("仓库管家")
        .size(1120, 800)
        .min_size(940, 620)
        .locale(Locale::zh_cn())
        .icon(bitmap);
    cpui::run(options, RepoMan::new().scanning_on_start())
}
