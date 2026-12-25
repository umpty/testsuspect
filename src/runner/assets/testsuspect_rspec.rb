require "json"
require "rspec/core"

class TestsuspectFormatter
  RSpec::Core::Formatters.register self, :start, :example_started, :example_passed, :example_failed, :example_pending, :message

  def initialize(_output)
    @report = ENV["TESTSUSPECT_REPORT"]
  end

  def write(event)
    File.open(@report, "a") { |file| file.puts(JSON.generate(event)) } if @report
  end

  def id(example)
    file, name = example.id.split("[", 2)
    { file: file, name: "[#{name}", title: example.full_description.scrub }
  end

  def start(_)
    configuration = RSpec.configuration
    configuration.example_status_persistence_file_path = nil if ENV["TESTSUSPECT_ONLY"]
    write(event: "info", seed: configuration.seed_used? ? configuration.seed.to_s : nil)
  end

  def example_started(notification)
    write({ event: "start" }.merge(id(notification.example)))
  end

  def example_passed(notification)
    write({ event: "result", result: "passed" }.merge(id(notification.example)))
  end

  def example_failed(notification)
    message = notification.example.execution_result.exception.to_s.scrub[0, 2000]
    write({ event: "result", result: "failed", message: message }.merge(id(notification.example)))
  end

  def example_pending(notification)
    write({ event: "result", result: "skipped" }.merge(id(notification.example)))
  end

  def message(notification)
    write(event: "problem", message: notification.message.scrub[0, 4000]) if notification.message.include?("error occurred outside")
  end
end
