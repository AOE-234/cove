# frozen_string_literal: true

# Read the bounded v2 CSV written by prev-frame-timing. Times describe work
# through submission to the compositor, not when the display showed a frame.
abort "Usage: ruby tools/scroll-frames.rb RECORDING.csv" unless ARGV.size == 1
build = /(?:unknown|[0-9a-fA-F]{7,40}\+?)/
fields = %w[
  build session_utc_us window seq last_input_us previous_submit_us frame_begin_us
  update_start_us update_end_us update_total_us messages batches last_batch_messages
  layout_end_us layout_total_us draw_start_us draw_end_us submit_return_us
  uploaded_tiles rgba_bytes thumbnails page_bucket windows pacing_enabled tick_us
  callback_us target_us input_count pixel_dx pixel_dy line_dx line_dy pinch_count
  magnification_sum
]
deltas = %w[pixel_dx pixel_dy line_dx line_dy magnification_sum]
times = []
File.open(ARGV.first, "rb") do |file|
  abort "Expected a v2 recording" unless file.gets&.match?(/\A# prev-frame-v2 build=#{build}\n\z/)
  abort "Unexpected frame columns" unless file.gets == fields.join(",") + "\n"
  file.each_line do |line|
    # A concurrent append may still be writing the final line.
    break unless line.end_with?("\n")

    cells = line.chomp.split(",", -1)
    valid = cells.size == fields.size && cells.first.match?(/\A#{build}\z/)
    row = fields.zip(cells).to_h
    valid &&= fields.drop(1).all? do |name|
      value = row.fetch(name)
      deltas.include?(name) ? Float(value, exception: false)&.finite? : value.match?(/\A\d+\z/)
    end
    abort "Invalid frame on line #{file.lineno}" unless valid

    times << (row.fetch("submit_return_us").to_i - row.fetch("frame_begin_us").to_i)
  end
end

puts "#{times.length} recorded frames"
unless times.empty?
  times.sort!
  [50, 95, 99].each do |percent|
    index = (times.length * percent / 100.0).ceil - 1
    puts format("Frame begin to submit p%d: %.3f ms", percent, times[index] / 1000.0)
  end
end
