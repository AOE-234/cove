cask "cove" do
  version "0.11.0"
  sha256 "ffec0c8f3c9b49e1a4c2721c30efc2b8c958140a321b830906f2792628cda359"

  url "https://github.com/AOE-234/cove/releases/download/v#{version}/Cove-#{version}-arm64.dmg"
  name "Cove"
  desc "PDF, Markdown, and image viewer"
  homepage "https://github.com/AOE-234/cove"

  depends_on arch: :arm64
  depends_on macos: :big_sur

  app "Cove.app"
end
