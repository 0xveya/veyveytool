const FOLDERS: [(&str, &str, bool); 1] = [("src/resources/asm/", "bloodborne", false)];

fn main() {
    assemble::object::build(&FOLDERS)
}
