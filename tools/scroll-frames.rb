#!/usr/bin/env ruby
# Local-only reader for prev's bounded frame log. Times are in microseconds.
require 'csv'
require 'time'

path = ARGV.fetch(0) { File.expand_path('~/Library/Application Support/prev/scroll-frames-v2.csv') }
abort("No scrolling measurements in #{path}") unless File.file?(path)
lines = File.readlines(path)
lines.pop unless lines.empty? || lines.last.end_with?("\n")
rows = CSV.parse(lines.reject { |line| line.start_with?('#') }.join, headers: true)
abort 'Unknown frame log format' unless rows.headers.include?('submit_return_us')
puts "Observed application submission cadence. The display can present at a different rate."
rows.group_by { |row| [row['build'], row['pacing_enabled']] }.each do |(build, mode), records|
  puts "Pacing #{mode == '1' ? 'on' : mode == '0' ? 'off' : 'unrecorded (v1)'}"
  target_gaps = []
  callback_to_submit = []
  input_age = []
  late_targets = 0
  above_one_period = 0
  duplicate_targets = 0
  folded = 0
  multiple = 0
  intervals = []
  gaps = 0
  invalid = 0
  groups = records.group_by { |r| [r['session_utc_us'],r['window']] }
  groups.each do |(session, window), events|
    last_seq = nil
    previous_target = nil
    events.each do |row|
      seq = row['seq'].to_i
      next if seq.zero? # RAM-only idle context preceding a gesture
      gap = last_seq && seq != last_seq+1
      gaps += [seq-last_seq-1,0].max if gap
      last_seq = seq
      finish = row['submit_return_us'].to_i
      previous = row['previous_submit_us'].to_i
      if mode
        count = row['input_count'].to_i
        folded += count
        multiple += 1 if count > 1
        input_age << (finish-row['last_input_us'].to_i)/1000.0 if count > 0
        target, stamp, callback = row.values_at('target_us','tick_us','callback_us').map(&:to_i)
        if target > stamp && stamp > 0 && callback > 0
          callback_to_submit << (finish-callback)/1000.0
          late_targets += 1 if finish > target
          if previous_target && previous > 0 && !gap
            interval = target - previous_target
            target_gaps << interval/1000.0
            above_one_period += 1 if interval > (target-stamp)*1.5
            duplicate_targets += 1 if interval < (target-stamp)*0.5
          end
        end
        previous_target = target.positive? ? target : nil
      end
      # First frames after idle have no known scrolling predecessor.
      next if previous.zero? || gap
      delta = finish-previous
      if delta <= 0
        invalid += 1
        next
      end
      intervals << [session.to_i+previous,session.to_i+finish,delta]
      next if delta <= 12_000
      draw_start,draw_end = row.values_at('draw_start_us','draw_end_us').map(&:to_i)
      update,layout = row.values_at('update_total_us','layout_total_us').map(&:to_i)
      draw = draw_end-draw_start
      handoff = finish-draw_end
      residual = delta-update-layout-draw-handoff
      utc = Time.at(*((session.to_i+finish).divmod(1_000_000))).utc.iso8601(6)
      puts "%s %s window=%s stall=%.2fms update=%.2f layout=%.2f draw=%.2f renderer_submit=%.2f other=%.2f input_age=%.2f tiles=%s bytes=%s msgs=%s" %
        [build,utc,window,delta/1000.0,update/1000.0,layout/1000.0,draw/1000.0,handoff/1000.0,residual/1000.0,(finish-row['last_input_us'].to_i)/1000.0,*row.values_at('uploaded_tiles','rgba_bytes','messages')]
    end
  end
  # Each interval is from one scrolling document window. Overlap across
  # windows is reported as window-time, never silently merged as elapsed time.
  t = intervals.sum { |a| a.last }
  stalls = intervals.count { |a| a.last > 12_000 }
  buckets = [0,0,0]
  intervals.each { |a| d=a.last; buckets[d<=12_000 ? 0 : d<=20_833 ? 1 : 2] += d }
  puts "Build #{build}: #{records.size} recorded frames, #{intervals.size} timed intervals, #{gaps} known dropped rows, #{invalid} invalid intervals."
  if mode
    p95 = ->(values) { values.empty? ? 'n/a' : format('%.3f', values.sort[(values.length*0.95).ceil-1]) }
    puts "Native inputs #{folded}; frames with multiple inputs #{multiple}; input to submission p95 #{p95.call(input_age)} ms."
    puts "Submitted display ticks #{callback_to_submit.size}; CPU returns after target #{late_targets}; callback to submission p95 #{p95.call(callback_to_submit)} ms."
    puts "Consecutive active target intervals #{target_gaps.size}; p95 #{p95.call(target_gaps)} ms; over 1.5 periods #{above_one_period}; under 0.5 periods #{duplicate_targets}."
  end
  if t.positive?
    puts "Scrolling window-minutes %.4f; stalls %d; stalls per minute %.2f" % [t/60_000_000.0,stalls,60_000_000.0*stalls/t]
    puts "Share of observed scrolling time: 120-like (<=12 ms) %.1f%%, 60-like (12–20.833 ms) %.1f%%, slower (>20.833 ms) %.1f%%" % buckets.map { |n| 100.0*n/t }
  else
    puts "Insufficient consecutive scrolling frames for rates."
  end
end
