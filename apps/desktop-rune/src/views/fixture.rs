//! 无头场景夹具：内存里的示例条目（不写数据库），覆盖全部内容种类，供 `fixtures` 场景出图与断言。
//!
//! 夹具全部是自造数据，不含任何真实剪贴板内容。

use chrono::{Duration, Utc};
use clippi_core::core::types::{ClipboardItem, ContentType, FileData, FileInfo, RichData, TagInfo};

fn tag(id: i64, name: &str, color: &str) -> TagInfo {
    TagInfo {
        id,
        uid: format!("fixture-{id}"),
        name: name.to_owned(),
        color: color.to_owned(),
        updated_at: String::new(),
    }
}

fn ago(minutes: i64) -> chrono::DateTime<Utc> {
    Utc::now() - Duration::minutes(minutes)
}

/// 示例条目（按显示顺序）。
pub fn demo_items() -> Vec<ClipboardItem> {
    let mut items: Vec<ClipboardItem> = Vec::new();

    let mut text = ClipboardItem::new_text(
        1,
        "Clippi — 轻量剪贴板管理器：复制的内容会自动收集在这里。",
        ContentType::PlainText,
        None,
        None,
    );
    text.note = "发布前改的文案".to_owned();
    text.tags = vec![tag(1, "工作", "#3B82F6"), tag(2, "灵感", "#A855F7")];
    text.pinned = true;
    text.updated_at = ago(0);
    items.push(text);

    let mut link = ClipboardItem::new_text(
        2,
        "https://github.com/mecoren/clippi/releases/tag/v0.6.4",
        ContentType::PlainText,
        None,
        None,
    );
    link.meta_type = "link".to_owned();
    link.updated_at = ago(2);
    items.push(link);

    let mut color = ClipboardItem::new_text(3, "#207FFF", ContentType::PlainText, None, None);
    color.meta_type = "color".to_owned();
    color.updated_at = ago(9);
    items.push(color);

    let mut path = ClipboardItem::new_text(
        4,
        "C:\\Users\\demo\\Documents\\设计稿\\homepage-v3.png",
        ContentType::PlainText,
        None,
        None,
    );
    path.meta_type = "path".to_owned();
    path.updated_at = ago(26);
    items.push(path);

    let mut email =
        ClipboardItem::new_text(5, "support@clippi.app", ContentType::PlainText, None, None);
    email.meta_type = "email".to_owned();
    email.updated_at = ago(40);
    items.push(email);

    let mut secret = ClipboardItem::new_text(
        6,
        "sk-live-EXAMPLEKEY0000000000000000000000",
        ContentType::PlainText,
        None,
        None,
    );
    secret.meta_type = "secret".to_owned();
    secret.updated_at = ago(55);
    items.push(secret);

    let file_data = FileData {
        files: vec![
            FileInfo {
                name: "release-notes.pdf".to_owned(),
                path: "C:\\Users\\demo\\Downloads\\release-notes.pdf".to_owned(),
                is_dir: false,
            },
            FileInfo {
                name: "assets".to_owned(),
                path: "C:\\Users\\demo\\Downloads\\assets".to_owned(),
                is_dir: true,
            },
            FileInfo {
                name: "clippi-0.6.4-setup.exe".to_owned(),
                path: "C:\\Users\\demo\\Downloads\\clippi-0.6.4-setup.exe".to_owned(),
                is_dir: false,
            },
        ],
        ..FileData::default()
    };
    let mut files = ClipboardItem::new_file(7, &file_data, 0x7007, None, 4096);
    files.updated_at = ago(75);
    items.push(files);

    let mut image =
        ClipboardItem::new_image(8, "C:\\demo\\screenshot.png", 0x8008, 1280, 720, None);
    image.updated_at = ago(95);
    items.push(image);

    let markdown = RichData {
        html: Some(
            "<h1>周报</h1><ul><li>完成 rune 壳设计令牌</li><li>修复搜索去抖</li></ul>".to_owned(),
        ),
        ..RichData::default()
    };
    let mut md = ClipboardItem::new_text(
        9,
        "# 周报\n- 完成 rune 壳设计令牌\n- 修复搜索去抖",
        ContentType::RichText,
        None,
        Some(&markdown),
    );
    md.meta_type = "markdown".to_owned();
    md.updated_at = ago(130);
    items.push(md);

    let mut fav = ClipboardItem::new_text(
        10,
        "git rebase --onto wait feat/rune-ui",
        ContentType::PlainText,
        None,
        None,
    );
    fav.is_favorite = true;
    fav.updated_at = ago(60 * 24);
    items.push(fav);

    items
}
