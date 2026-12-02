//! Pack an item and the files it names into one bundle, or check a bundle.
//!
//! `cargo run --release -p svf-core --example bundle -- pack fixtures/items/digestive.item.ron digestive.svfb`
//! `cargo run --release -p svf-core --example bundle -- check digestive.svfb`

use svf_core::bundle::Bundle;

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["pack", input, output] => {
            let text = std::fs::read_to_string(input).unwrap_or_else(|e| fail(&format!("cannot read {input}: {e}")));
            // An item's files are looked up next to the item, by plain names.
            let folder = std::path::Path::new(input).parent().map(std::path::Path::to_path_buf).unwrap_or_default();
            let files = |name: &str| -> Result<Vec<u8>, String> {
                let plain = std::path::Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
                if !plain {
                    return Err("the file name must be a plain relative path".to_owned());
                }
                std::fs::read(folder.join(name)).map_err(|e| e.to_string())
            };
            let bundle = Bundle::pack(&text, &files).unwrap_or_else(|e| fail(&e.to_string()));
            let bytes = bundle.to_bytes();
            std::fs::write(output, &bytes).unwrap_or_else(|e| fail(&format!("cannot write {output}: {e}")));
            println!("{output}: {} bytes, item + {} file(s): {}", bytes.len(), bundle.file_names().count(), bundle.file_names().collect::<Vec<_>>().join(", "));
        }
        ["check", input] => {
            let bytes = std::fs::read(input).unwrap_or_else(|e| fail(&format!("cannot read {input}: {e}")));
            let bundle = Bundle::from_bytes(&bytes).unwrap_or_else(|e| fail(&format!("{input}: {e}")));
            let item = bundle.compile().unwrap_or_else(|e| fail(&format!("{input}: the item does not compile: {e}")));
            let t = &item.structure.timelines()[0];
            println!("{input}: ok, parts {}, beats {}, duration {:.1} s", item.structure.parts().len(), t.beats().len(), t.duration());
        }
        _ => fail("usage: bundle pack <item.ron> <out.svfb> | bundle check <file.svfb>"),
    }
}
