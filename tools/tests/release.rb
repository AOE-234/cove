require "tmpdir"
require "yaml"
Dir.chdir(File.expand_path("../..", __dir__)) do
  jobs = YAML.load_file(".github/workflows/release.yml").fetch("jobs")
  jobs.each_value do |job|
    job.fetch("steps").map { |step| step["run"] }.compact.each { |s| abort unless system("/bin/bash","-n","-c",s) }
  end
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
    end
  end
end
