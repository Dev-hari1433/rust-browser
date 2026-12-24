/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Clearing web storage as a whole. Servo's embedding API clears it by registered domain,
//! which leaves out IP addresses and local names, and always for normal and private tabs
//! together. Not part of Servo; see README.md.

use std::sync::{Mutex, PoisonError};

use servo_base::generic_channel::{self, GenericSender};
use storage_traits::webstorage_thread::{WebStorageThreadMsg, WebStorageType};

struct WebStorage {
    sender: GenericSender<WebStorageThreadMsg>,
    private: bool,
}

/// Process-wide, like Servo itself.
static THREADS: Mutex<Vec<WebStorage>> = Mutex::new(Vec::new());

pub(crate) fn set_web_storage(sender: GenericSender<WebStorageThreadMsg>, private: bool) {
    let mut threads = THREADS.lock().unwrap_or_else(PoisonError::into_inner);
    threads.push(WebStorage { sender, private });
}

/// Empties `localStorage` and `sessionStorage` of all sites, for either the private or the
/// normal tabs, and returns when that is done.
pub fn clear_web_storage(private: bool) {
    let senders: Vec<_> = {
        let threads = THREADS.lock().unwrap_or_else(PoisonError::into_inner);
        let matching = threads.iter().filter(|thread| thread.private == private);
        matching.map(|thread| thread.sender.clone()).collect()
    };
    for sender in senders {
        for storage_type in [WebStorageType::Local, WebStorageType::Session] {
            let Some((reply, done)) = generic_channel::channel() else {
                return;
            };
            // No sites at all stands for every site.
            let message = WebStorageThreadMsg::ClearDataForSites(reply, storage_type, vec![]);
            if sender.send(message).is_ok() {
                let _ = done.recv();
            }
        }
    }
}
