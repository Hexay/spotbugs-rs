# Written by tools/release/packages.py.
class SpotbugsRs < Formula
  desc "Unofficial Rust port of SpotBugs, which finds bugs in Java programs"
  homepage "https://github.com/Hexay/spotbugs-rs"
  version "0.1.0"
  license "LGPL-2.1-or-later"

  depends_on "openjdk@17"
  conflicts_with "spotbugs", because: "both install `spotbugs`"

  on_macos do
    on_arm do
      url "https://github.com/Hexay/spotbugs-rs/releases/download/v0.1.0/spotbugs-rs-aarch64-apple-darwin.tar.gz"
      sha256 "0bdac7696edfe71eab35c5885175564290843cef0673e68efcecc3a6bf2fa2ee"
    end
    on_intel do
      url "https://github.com/Hexay/spotbugs-rs/releases/download/v0.1.0/spotbugs-rs-x86_64-apple-darwin.tar.gz"
      sha256 "9a028e07b6fb0e02a21889fa9ef66d5ad6769e777c8d542fb2b06914f746b1c8"
    end
  end
  on_linux do
    on_arm do
      url "https://github.com/Hexay/spotbugs-rs/releases/download/v0.1.0/spotbugs-rs-aarch64-unknown-linux-musl.tar.gz"
      sha256 "4b1a6c82e7abdd3919456a4b7b4931516b792c78741a58b99e77511670daa44b"
    end
    on_intel do
      url "https://github.com/Hexay/spotbugs-rs/releases/download/v0.1.0/spotbugs-rs-x86_64-unknown-linux-musl.tar.gz"
      sha256 "8b35ecb4c5862cc1f73717e8009b4db42114fd999f3c7671449dc62411950eb6"
    end
  end

  def install
    libexec.install "spotbugs"
    (bin/"spotbugs").write_env_script libexec/"spotbugs", Language::Java.overridable_java_home_env("17")
  end

  test do
    assert_match "4.10.5", shell_output("#{bin}/spotbugs -version")
  end
end
