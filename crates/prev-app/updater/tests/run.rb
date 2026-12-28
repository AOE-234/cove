require "socket"
require "tmpdir"
Dir.chdir(File.expand_path("..", __dir__)) do
  Dir.mktmpdir("update-trial") do |dir|
    exe = File.join(dir,"tests")
    abort unless system("swiftc","Update.swift","Swap.swift","tests/main.swift","tests/steps.swift","-o",exe)
    server = TCPServer.new("127.0.0.1",0)
    requests = []
    worker = Thread.new do
      3.times do
        client = server.accept
        line = client.gets
        name = line.split[1].delete_prefix("/")
        raise unless %w[manifest signature archive].include?(name)
        requests << name
        while (header = client.gets) != "\r\n"
          raise if !header || header.match?(/^(cookie|authorization):/i)
        end
        data = File.binread(File.join(dir,name))
        client.write("HTTP/1.1 200 OK\r\nContent-Length: #{data.bytesize}\r\nConnection: close\r\n\r\n"+data)
        client.close
      end
    end
    abort unless system(exe,"http://127.0.0.1:#{server.addr[1]}",dir)
    worker.value
    abort unless requests == %w[manifest signature archive]
    server.close
  end
end
