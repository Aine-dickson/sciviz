//! Compile an item document to a structure file, so the output can be read.
//!
//! `cargo run --release -p svf-core --example compile_item -- fixtures/items/simple-circuit.item.ron out.ron`

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output] = args.as_slice() else {
        eprintln!("usage: compile_item <item.ron> <structure.ron>");
        std::process::exit(2);
    };
    let text = std::fs::read_to_string(input).unwrap_or_else(|e| {
        eprintln!("cannot read {input}: {e}");
        std::process::exit(1);
    });
    // An item's files (a tract and its meshes) are looked up next to the item, by plain names.
    let folder = std::path::Path::new(input).parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let files = |name: &str| -> Result<Vec<u8>, String> {
        let plain = std::path::Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if !plain {
            return Err("the file name must be a plain relative path".to_owned());
        }
        std::fs::read(folder.join(name)).map_err(|e| e.to_string())
    };
    match svf_core::item::compile_str_with(&text, &files) {
        Ok(item) => {
            std::fs::write(output, item.to_ron()).unwrap_or_else(|e| {
                eprintln!("cannot write {output}: {e}");
                std::process::exit(1);
            });
            let t = &item.structure.timelines()[0];
            println!("parts {}, beats {}, duration {:.1} s", item.structure.parts().len(), t.beats().len(), t.duration());
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
