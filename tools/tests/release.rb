require "json"
require "tmpdir"
require "yaml"
Dir.chdir(File.expand_path("../..", __dir__)) do
  jobs = YAML.load_file(".github/workflows/release.yml").fetch("jobs")
  jobs.each_value do |job|
    job.fetch("steps").map { |step| step["run"] }.compact.each { |s| abort unless system("/bin/bash","-n","-c",s) }
  end
  # A practice run and the tag must meet the same compiler, whenever they run.
  flows = Dir[".github/workflows/*.yml"].to_h { |file| [file, File.read(file)] }
  named = flows.flat_map { |file, text| text.scan(/(?:toolchain:|RUSTUP_TOOLCHAIN:|toolchain install) *(\S+)/).map { |found| [file, *found] } }
  loose = named.reject { |_, version| version.match?(/\A\d+\.\d+\.\d+\z/) }
  abort "A workflow names no fixed compiler: #{loose.uniq}" unless loose.empty?
  abort "The workflows name different compilers: #{named.uniq}" unless named.size > 3 && named.map(&:last).uniq.size == 1
  # Nothing in Cove is built with these two, and the release job holds the signing keys.
  flows.each { |file, text| abort "#{file} installs a program nobody needs" if text.match?(/brew install.*\b(?:cmake|ninja)\b/) }
  # Cove edits Markdown, opens it under every one of its endings, and may talk
  # to an Assistant server on the reader's own network.
  list = File.read("packaging/macos/bundle.sh")[/Info\.plist" <<EOF$\n(.*?)^EOF$/m, 1] or abort "bundle.sh writes no Info.plist"
  told = JSON.parse(IO.popen(%w[plutil -convert json -o - -], "r+") { |io| io.write(list); io.close_write; io.read })
  abort "The app may not reach the reader's own network" unless told.dig("NSAppTransportSecurity", "NSAllowsLocalNetworking") == true
  markdown = "net.daringfireball.markdown"
  role = told.fetch("CFBundleDocumentTypes").find { |type| type["LSItemContentTypes"].include?(markdown) }["CFBundleTypeRole"]
  abort "Markdown is opened as #{role}, not as Editor" unless role == "Editor"
  endings = told.fetch("UTImportedTypeDeclarations").find { |type| type["UTTypeIdentifier"] == markdown }.dig("UTTypeTagSpecification", "public.filename-extension")
  known = JSON.parse(File.read("crates/prev-chrome/src/filetype.rs")[/pub const MARKDOWN_EXTENSIONS.*?= &(\[.*?\]);/m, 1])
  abort "macOS is told of #{endings}, the app opens #{known}" unless endings.sort == known.sort
  steps = jobs.fetch("release").fetch("steps")
  scripts = steps.map { |step| step["run"] }.compact
  package = scripts.find { |s| s.include?("jq -n --arg version") }
  manifest = package[/^jq -n --arg version.*? > cove-update.json$/m] or abort
  Dir.mktmpdir("manifest") do |dir|
    exe = File.join(dir,"tests")
    abort unless system("swiftc","-parse-as-library","-D","SIGNER_TEST","tools/cove-sign-manifest.swift","tools/tests/manifest.swift","-o",exe)
    Dir.chdir(dir) do
      zip = "Cove-0.14.24-arm64.zip"
      File.write(zip, "test package")
      env = {"zip"=>zip,"TAG"=>"v0.14.24","version"=>"0.14.24","build"=>"14.24","signer"=>"a"*64}
      abort unless system(env, "/bin/bash","-ec",manifest)
      abort unless system(exe,"cove-update.json",zip)
      # Every installed Cove refuses an update file past its end date, the newest one too.
      days = (JSON.parse(File.read("cove-update.json")).fetch("expires") - Time.now.to_i) / 86_400.0
      abort "The update file ends after #{days.round} days, not two years" unless days.between?(729, 732)
    end
  end
  # The app, and so the disk image, carries the exact license text of every font inside the program.
  notices = File.read("packaging/macos/bundle.sh")[/^licenses=.*?(?=\n\n)/m] or abort "bundle.sh copies no licenses"
  Dir.mktmpdir("licenses") do |app|
    abort "The license texts cannot be copied" unless system({"root"=>Dir.pwd,"app"=>app}, "/bin/bash","-euc",notices)
    carried = ->(name) { File.read(File.join(app,"Contents/Resources/licenses",name)) }
    {"OFL-RobotoFlex.txt"=>"The Roboto Flex Project Authors", "OFL-DancingScript.txt"=>"The Dancing Script Project Authors",
     "OFL-STIXTwoMath.txt"=>"The STIX Fonts Project Authors", "LICENSE-MaterialSymbols.txt"=>"Apache License",
     "LICENSE-iced-MIT.txt"=>"Iced contributors", "LICENSE-COVE-AGPL-3.0.txt"=>"GNU AFFERO GENERAL PUBLIC LICENSE"
    }.each { |name, words| abort "#{name} is not the right license" unless carried[name].include?(words) }
    credits = carried["THIRD-PARTY.md"]
    ["Roboto Flex", "Dancing Script", "Material Symbols Rounded", "STIX Two Math", "URW++ fonts", "Iced-Icons"].each do |font|
      abort "THIRD-PARTY.md does not name #{font}" unless credits.include?("| [#{font}](")
    end
    # A new latex-rust may bring a new font or license text with it.
    packages = JSON.parse(IO.popen(%w[cargo metadata --locked --format-version 1 --filter-platform aarch64-apple-darwin], &:read))
    math = File.dirname(packages.fetch("packages").find { |package| package["name"] == "latex-rust" }.fetch("manifest_path"))
    {"OFL-STIXTwoMath.txt"=>"fonts/stix-two-math/OFL.txt", "NOTICE-LaTeX-Rust.txt"=>"NOTICE"}.each do |name, source|
      abort "Copy #{source} of latex-rust to packaging/licenses/#{name} again" unless carried[name] == File.read(File.join(math,source))
    end
    puts "PASS license texts of the fonts in the app"
  end
end
