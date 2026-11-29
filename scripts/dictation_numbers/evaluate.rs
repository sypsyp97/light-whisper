//! Offline candidate-level evaluation of the exact shipped Rust gate.
#[path = "../../src-tauri/src/services/number_format/gate.rs"]
mod gate;

use gate::{decide, Form};
use std::io::{self, BufRead};
use std::time::Instant;

fn main() {
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut fields = line.split('\t');
        let form = match fields.next().unwrap() {
            "0" => Form::Integer,
            "1" => Form::Hour,
            "2" => Form::Decimal,
            "3" => Form::PointFen,
            _ => panic!("unknown form"),
        };
        let left = fields.next().unwrap();
        let raw = fields.next().unwrap();
        let right = fields.next().unwrap();
        let start = Instant::now();
        let action = decide(left, raw, right, form);
        let nanos = start.elapsed().as_nanos();
        println!("{}\t{nanos}", action as usize);
    }
}
