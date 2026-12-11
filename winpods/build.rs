// Gives winpods.exe its icon.
fn main() {
    embed_resource::compile("assets/winpods.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
