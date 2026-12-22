fn main() {
    // The migrations are embedded in the binary; rebuild when one is added.
    println!("cargo:rerun-if-changed=migrations");
}
