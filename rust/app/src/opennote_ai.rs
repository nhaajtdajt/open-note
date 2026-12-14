//! The command AI agents run (Core/AgentCommands.cs): hands its arguments to the running app.

fn main() {
    std::process::exit(opennote_app::agent_command(std::env::args().skip(1).collect()));
}
