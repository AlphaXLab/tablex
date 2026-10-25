fn main() {
    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("../../assets/icons/TableX.ico");
        res.set("ProductName", "TableX");
        res.set("FileDescription", "TableX native database client");
        if let Err(err) = res.compile() {
            println!("cargo:warning=winres failed to embed TableX.ico: {err}");
        }
    }
}
