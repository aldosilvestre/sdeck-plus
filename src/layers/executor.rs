use super::{invalid, validate_action, Action};
use crate::keyboard::{parse_chord, Chord, Keyboard};
use std::{
    io,
    path::PathBuf,
    process::{Child, Command},
};

pub trait ProcessRunner {
    fn run(&mut self, argv: &[String]) -> io::Result<()>;
    /// Launch independently; test adapters can acknowledge without a real child.
    fn launch(&mut self, argv: &[String]) -> io::Result<Option<Child>> {
        self.run(argv)?;
        Ok(None)
    }
}

#[derive(Default)]
pub struct SystemProcessRunner;

impl ProcessRunner for SystemProcessRunner {
    fn run(&mut self, argv: &[String]) -> io::Result<()> {
        let Some((program, args)) = argv.split_first() else {
            return Err(invalid("empty process argv"));
        };
        let status = Command::new(program).args(args).status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("process exited with {status}")))
        }
    }

    fn launch(&mut self, argv: &[String]) -> io::Result<Option<Child>> {
        let Some((program, args)) = argv.split_first() else {
            return Err(invalid("empty process argv"));
        };
        Command::new(program).args(args).spawn().map(Some)
    }
}

pub trait KeyboardSender {
    fn send(&mut self, chord: &Chord) -> io::Result<()>;
}

impl KeyboardSender for Keyboard {
    fn send(&mut self, chord: &Chord) -> io::Result<()> {
        Keyboard::send(self, chord)
    }
}

/// One instance belongs to the serial layer worker, never to a GTK callback.
pub struct ActionExecutor<P, K> {
    pub(super) process: P,
    pub(super) keyboard: K,
    desktop: crate::desktop_actions::DesktopRuntime,
    applications: Vec<(PathBuf, Child)>,
}

impl<P: ProcessRunner, K: KeyboardSender> ActionExecutor<P, K> {
    pub fn new(process: P, keyboard: K) -> Self {
        Self {
            process,
            keyboard,
            desktop: crate::desktop_actions::DesktopRuntime::new(),
            applications: Vec::new(),
        }
    }

    pub fn execute(&mut self, action: &Action) -> io::Result<()> {
        self.execute_for("legacy", action)
    }

    /// Keep stateful desktop actions independent for each physical binding.
    pub fn execute_for(&mut self, binding_id: &str, action: &Action) -> io::Result<()> {
        validate_action(action)?;
        match action {
            Action::None => Ok(()),
            Action::Launch { executable, .. } => {
                if let Some(child) = self.process.launch(&action_argv(action)?)? {
                    self.applications.push((executable.clone(), child));
                }
                Ok(())
            }
            Action::Feature(crate::features::FeatureAction::Desktop(action)) => self
                .desktop
                .execute_for(binding_id, action, &mut self.keyboard),
            Action::Feature(_) => Err(invalid("action requires the application runtime")),
            Action::KeyPress { key } => {
                let chord = parse_chord(&[], key).map_err(|error| invalid(&error))?;
                if !chord.modifiers().is_empty() {
                    return Err(invalid(
                        "Press key accepts one key only; use Shortcut for modifiers",
                    ));
                }
                self.keyboard.send(&chord)
            }
            Action::Shortcut { modifiers, key } => {
                let chord = parse_chord(modifiers, key).map_err(|error| invalid(&error))?;
                self.keyboard.send(&chord)
            }
            _ => self.process.run(&action_argv(action)?),
        }
    }

    /// Report delayed adapter failures without waiting for an application exit.
    pub fn poll_errors(&mut self) -> Vec<String> {
        let mut errors = self.desktop.poll_errors();
        let mut index = 0;
        while index < self.applications.len() {
            match self.applications[index].1.try_wait() {
                Ok(None) => index += 1,
                outcome => {
                    let (executable, _) = self.applications.swap_remove(index);
                    match outcome {
                        Ok(Some(status)) if !status.success() => {
                            errors.push(format!("{} exited with {status}", executable.display()))
                        }
                        Err(error) => errors.push(format!("{}: {error}", executable.display())),
                        Ok(Some(_)) => {}
                        Ok(None) => unreachable!("running children are retained"),
                    }
                }
            }
        }
        errors
    }
}

fn action_argv(action: &Action) -> io::Result<Vec<String>> {
    Ok(match action {
        Action::Launch { executable, args } => {
            let mut argv = Vec::with_capacity(args.len() + 1);
            argv.push(executable.to_string_lossy().into_owned());
            argv.extend(args.iter().cloned());
            argv
        }
        Action::Command(command) => vec!["/bin/sh".into(), "-c".into(), command.clone()],
        Action::None
        | Action::KeyPress { .. }
        | Action::Shortcut { .. }
        | Action::SwitchLayer(_)
        | Action::Emit(_)
        | Action::Feature(_) => {
            return Err(invalid("action does not execute an external process"));
        }
    })
}
