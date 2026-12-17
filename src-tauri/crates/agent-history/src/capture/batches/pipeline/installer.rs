//! Complete verified groups in order under one publication gate. The installer
//! borrows that protection until every submitted source switch has drained.
use super::*;
use group::Committed;

pub(super) type Verified = (usize, Result<(Group<VerifiedRevision>, Installed)>);
type Job = (usize, Committed);
type Reply = (usize, Result<Installed>);

struct Installer<'a> {
    send: Sender<Job>,
    installed: Receiver<Reply>,
    pending: usize,
    events: &'a Sender<Event>,
    failed: bool,
}

impl Installer<'_> {
    fn finish(&mut self, reply: Reply) -> Result<()> {
        let (id, result) = reply;
        self.pending -= 1;
        self.failed |= result.is_err();
        self.emit(Event::Finished(id, result))
    }

    fn emit(&self, event: Event) -> Result<()> {
        self.events.send(event).map_err(|_| Error::Integrity("Evidence writer disconnected".into()))
    }

    fn receive(&mut self) -> Result<()> {
        let reply = self
            .installed
            .recv()
            .map_err(|_| Error::Integrity("model installer disconnected".into()))?;
        self.finish(reply)
    }

    fn collect_ready(&mut self) -> Result<()> {
        while let Ok(reply) = self.installed.try_recv() {
            self.finish(reply)?;
        }
        Ok(())
    }

    fn drain(&mut self) -> Result<()> {
        while self.pending != 0 {
            self.receive()?;
        }
        Ok(())
    }

    fn make_room(&mut self) -> Result<()> {
        if self.pending == 2 {
            self.receive()?;
        }
        Ok(())
    }

    fn offer(&mut self, ctx: &Context<'_>, (id, checked): Verified) -> Result<()> {
        self.collect_ready()?;
        let (group, rejected) = match checked {
            Ok(result) => result,
            Err(e) => {
                self.failed = true;
                return self.emit(Event::Rejected(id, Some(e)));
            }
        };
        if !self.failed {
            self.make_room()?;
        }
        if self.failed {
            return self.emit(Event::Rejected(id, None));
        }
        if group.len() == 0 {
            // No public switch. Deliver failed file slots in the same order as installs.
            self.drain()?;
            return self.emit(Event::Finished(id, Ok(rejected)));
        }
        match ctx.complete(id, group, self.events, rejected) {
            Ok(committed) => {
                self.send
                    .send((id, committed))
                    .map_err(|_| Error::Integrity("model installer disconnected".into()))?;
                self.pending += 1;
                Ok(())
            }
            Err(e) => {
                self.failed = true;
                self.emit(Event::Rejected(id, Some(e)))
            }
        }
    }

    fn drive(&mut self, ctx: &Context<'_>, checks: Receiver<Verified>) -> Result<()> {
        while let Ok(first) = checks.recv() {
            let _gate = ctx
                .dest
                .archive
                .publication_gate
                .lock()
                .map_err(|_| Error::Integrity("publication lock".into()))?;
            self.offer(ctx, first)?;
            // Give other gate users a turn after at most a window's work. While
            // an install is outstanding, either a verified group or its receipt
            // can arrive first. Do not wait for an install just to poll the verifier.
            'batch: for _ in 1..MAX_GROUPS {
                let next = loop {
                    if let Ok(ready) = checks.try_recv() {
                        break ready;
                    }
                    if self.pending == 0 {
                        break 'batch;
                    }
                    crossbeam_channel::select! {
                        recv(checks) -> value => match value { Ok(v) => break v, Err(_) => break 'batch },
                        recv(self.installed) -> reply => self.finish(reply.map_err(|_| Error::Integrity("model installer disconnected".into()))?)?,
                    }
                };
                self.offer(ctx, next)?;
            }
            self.drain()?;
        }
        Ok(())
    }
}

pub(super) fn run(
    ctx: &Context<'_>,
    checks: Receiver<Verified>,
    events: Sender<Event>,
) -> Result<()> {
    std::thread::scope(|scope| {
        // One running install and one queued install.
        let (send, groups) = crossbeam_channel::bounded::<Job>(1);
        let (done, installed) = crossbeam_channel::unbounded();
        let model = std::thread::Builder::new().name("capture-model".into()).spawn_scoped(
            scope,
            move || {
                for (id, group) in groups {
                    if done.send((id, ctx.install(group))).is_err() {
                        break;
                    }
                }
            },
        )?;
        let mut installer =
            Installer { send, installed, pending: 0, events: &events, failed: false };
        let result = installer.drive(ctx, checks);
        drop(installer);
        model.join().map_err(|_| Error::Integrity("model installer panicked".into()))?;
        result
    })
}
