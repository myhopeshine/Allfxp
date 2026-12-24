fn main() {
    slint_build::compile("ui/app.slint").expect("ui/app.slint 编译失败");
    println!("cargo:rerun-if-changed=ui/app.slint");
}