//! What the numbers in the patch of an Allen & Heath console mean, as Mixing Station lists them.

use serde_json::Value;

/// All signals that can be chosen somewhere, by number.
#[derive(Debug, Clone, Default)]
pub(crate) struct Signals(Vec<(u64, String)>);

impl Signals {
    /// The body of `/console/data/definitions2/…`.
    pub fn of(body: &Value) -> Self {
        let list = body["value"]["enums"].as_array();
        let signal = |s: &Value| Some((s["id"].as_u64()?, s["name"].as_str()?.to_owned()));
        Self(list.into_iter().flatten().filter_map(signal).collect())
    }

    pub fn name(&self, id: u64) -> Option<&str> {
        let found = self.0.iter().find(|(i, _)| *i == id);
        found.map(|(_, name)| name.as_str())
    }

    /// The input channel (from 0) this signal is. They are listed in order; the two sides of a
    /// stereo channel have the same name, so the name does not tell.
    pub fn channel(&self, id: u64) -> Option<usize> {
        self.place(id, |name| name.starts_with("Input - "))
    }

    /// The number of the preamp at this socket. Preamps are numbered through all sockets that can
    /// have one: 396 on an Avantis, 512 on a dLive.
    pub fn preamp(&self, id: u64) -> Option<usize> {
        self.place(id, |name| {
            let local = name.starts_with("Local Socket") && !name.contains("AES");
            local
                || ["MixRack ", "SLink", "I/O Port "]
                    .iter()
                    .any(|s| name.starts_with(s))
        })
    }

    fn place(&self, id: u64, is_one: impl Fn(&str) -> bool) -> Option<usize> {
        let mut all = self.0.iter().filter(|(_, name)| is_one(name));
        all.position(|(i, _)| *i == id)
    }
}
