fn main() {
    for f in ["src/wrapper.cpp", "signalsmith-stretch.h", "signalsmith-linear/fft.h", "signalsmith-linear/linear.h", "signalsmith-linear/stft.h"] {
        println!("cargo::rerun-if-changed={f}");
    }
    // Always optimized: a debug build couldn't keep up with the music.
    cc::Build::new().file("src/wrapper.cpp").include(".").cpp(true).std("c++14").opt_level(2).warnings(false).define("NDEBUG", None).compile("signalsmith-stretch");
}
