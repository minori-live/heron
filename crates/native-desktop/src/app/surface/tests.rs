mod smoke;

use super::*;

#[test]
#[ignore = "generates the host component declarations for the TypeScript checker"]
fn emit_ui_types() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/target");
    std::fs::create_dir_all(&root).unwrap();
    let declarations = nsh_core::element::declarations(&components(), &[]);
    let imports = "import type { ComponentHostProps, JSX, ViewRef } from 'nsh/types';\n";
    std::fs::write(root.join("heron.d.ts"), format!("{imports}{declarations}")).unwrap();
}
