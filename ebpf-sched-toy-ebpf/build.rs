use which::which;

fn main() -> Result<(), which::Error> {
    let bpf_linker = which("bpf-linker")?;
    println!("cargo:rerun-if-changed={}", bpf_linker.display());
    Ok(())
}
