//! What `toString` of BCEL's `Module` returns.

use super::constants::value;
use crate::classfile::reader::{Reader, Result};
use crate::classfile::{Constant, ConstantPool};

pub fn text(r: &mut Reader, pool: &ConstantPool) -> Result<String> {
    let name = value(pool, r.u16()?)?;
    let flags = r.u16()?;
    let mut out = format!("Module:\n  name:    {name}\n  flags:   {flags:04x}\n");
    out += &format!("  version: {}\n", version(r, pool)?);
    let requires = r.list(|r| {
        let (name, flags) = (value(pool, r.u16()?)?, r.u16()?);
        Ok(format!("{name}, {flags:04x}, {}", version(r, pool)?))
    })?;
    let packages = |r: &mut Reader| {
        r.list(|r| {
            let (name, flags) = (value(pool, r.u16()?)?, r.u16()?);
            Ok(format!("{name}, {flags:04x}, {}", targets(r, pool, "to")?))
        })
    };
    let (exports, opens) = (packages(r)?, packages(r)?);
    let uses = r.list(|r| value(pool, r.u16()?))?;
    let provides = r.list(|r| Ok(format!("{}, {}", value(pool, r.u16()?)?, targets(r, pool, "with")?)))?;
    let sections = [
        ("requires", requires),
        ("exports", exports),
        ("opens", opens),
        ("uses", uses),
        ("provides", provides),
    ];
    for (name, lines) in sections {
        out += &format!("  {name}({}):\n", lines.len());
        for line in lines {
            out += &format!("    {line}\n");
        }
    }
    out.pop();
    Ok(out)
}

fn version(r: &mut Reader, pool: &ConstantPool) -> Result<String> {
    let index = r.u16()?;
    if index == 0 { Ok("0".to_owned()) } else { pool.utf8(index).map(str::to_owned) }
}

fn targets(r: &mut Reader, pool: &ConstantPool, label: &str) -> Result<String> {
    let targets = r.list(|r| {
        let index = r.u16()?;
        match pool.get(index)? {
            // Unlike the name of a class, that of a module is written as it is.
            Constant::Module(name) => pool.utf8(*name).map(str::to_owned),
            _ => value(pool, index),
        }
    })?;
    let lines: String = targets.iter().map(|target| format!("\n      {target}")).collect();
    Ok(format!("{label}({}):{lines}", targets.len()))
}
