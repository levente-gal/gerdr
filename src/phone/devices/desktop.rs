//! What a gerdr with a window adds to `devices`.

use super::*;
use crate::Gerdr;
use calloop::channel;

impl Gerdr {
    /// Open the Phone connections dialog.
    pub fn open_phones(&mut self) {
        self.open_tasks_of(0, true);
    }

    /// Press a button of the Phone connections dialog.
    pub fn phone_do(&mut self, what: PhoneDo) {
        let seen = &self.keep.phone;
        let verb = match what {
            PhoneDo::Stop if seen.in_unit => "stop",
            PhoneDo::Stop => {
                let Some(server) = &seen.server else {
                    return self.show_warning("The web view isn't running".to_owned());
                };
                // Started by hand, not as the unit: it ends with its signal.
                // The pid is the server's, checked against its command line just now.
                let pid = crate::sys::process::Pid(server.pid);
                match crate::sys::process::signal(pid, crate::sys::process::Signal::End) {
                    Ok(()) => self.show_success("Stopped the web view".to_owned()),
                    Err(err) => self.show_error(format!("Couldn't stop the web view: {err}")),
                }
                return self.look_at_kept();
            }
            PhoneDo::Start => "start",
            PhoneDo::Restart => "restart",
            _ => {
                match act_on_devices(&what) {
                    Ok(said) => self.show_success(said),
                    Err(err) => self.show_error(format!("Couldn't change the phones: {err}")),
                }
                return self.look_at_kept();
            }
        };
        self.phone_unit(verb);
    }

    /// Start, stop or restart (`verb`) the web view's service, off the loop's thread; what
    /// it did shows when it is done.
    fn phone_unit(&mut self, verb: &'static str) {
        let (tx, rx) = channel::channel::<Result<(), String>>();
        let done = move |event, _: &mut (), state: &mut Gerdr| {
            let channel::Event::Msg(result) = event else {
                return;
            };
            let done = match verb {
                "stop" => "Stopped",
                "start" => "Started",
                _ => "Restarted",
            };
            match result {
                Ok(()) => state.show_success(format!("{done} the web view")),
                Err(err) => state.show_error(format!("Couldn't {verb} the web view: {err}")),
            }
            state.look_at_kept();
        };
        if let Err(err) = self.loop_handle.insert_source(rx, done) {
            return self.show_error(format!("Couldn't {verb} the web view: {err}"));
        }
        std::thread::spawn(move || {
            let result = crate::sys::service::user_unit(verb, UNIT);
            // The loop ends only with gerdr.
            let _ = tx.send(result);
        });
    }
}
