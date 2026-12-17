//! Private seals use fixed credits until completion. An ordered coordinator owns
//! the publication gate while a separate ordered installer drains its receipts.
//! The Evidence writer never waits inside a transaction for either worker.
use super::*;
mod group;
mod installer;
use crate::archive::{EvidenceBatch, LaneStage, RevisionInfo, VerifiedRevision, WriteBatch};
use crate::capture::publication_timer::Publisher;
use crossbeam_channel::{Receiver, Sender};
pub(super) use group::Group;
use group::{Context, Installed};
use std::collections::{HashMap, HashSet};

const PRIVATE_GROUPS: usize = 3;
enum Event {
    Complete(usize, Vec<(usize, BatchFile<VerifiedRevision>)>, Sender<EvidenceBatch>),
    Finished(usize, Result<Installed>),
    Rejected(usize, Option<Error>),
}
struct Flight {
    sources: HashSet<String>,
    private_credit: bool,
}

#[derive(Default)]
struct Receipts {
    windows: VecDeque<(Window, usize)>,
    installed: VecDeque<(usize, Prepared, Option<i64>)>,
    events: HashMap<i64, crate::archive::MemberReceipt>,
}
impl Receipts {
    fn deliver(&mut self, reply: &Sender<Window>) {
        while let Some((window, remaining)) = self.windows.front_mut() {
            if *remaining == 0 {
                let _ = reply.send(self.windows.pop_front().unwrap().0);
                continue;
            }
            let Some((_, _, member)) = self.installed.front() else { break };
            if member.is_some_and(|id| !self.events.contains_key(&id)) {
                break;
            }
            let (ordinal, mut item, member) = self.installed.pop_front().unwrap();
            if let (Some(id), Prepared::Published(_, event)) = (member, &mut item) {
                *event = self.events.remove(&id).expect("committed membership");
            }
            window.queue[ordinal - window.first] = Some(item);
            *remaining -= 1;
        }
    }
}

pub(super) fn run(
    dest: Destination<'_>,
    options: &BackupOptions,
    files: &[PlannedFile],
    publisher: &Publisher<'_>,
    notices: Option<&Notices>,
    requests: Receiver<Window>,
    reply: Sender<Window>,
) -> Result<()> {
    let admitted = BackupOptions { cancel: Default::default(), ..options.clone() };
    let ctx = Context {
        dest,
        files,
        options: &admitted,
        stop: &options.cancel,
        notices,
        members: Default::default(),
        parser: super::super::projection::parser_version(
            dest.root.harness,
            options.max_record_bytes as u64,
            options.max_decoded_bytes,
            None,
        ),
    };
    std::thread::scope(|scope| {
        // The consumer caps outstanding windows and each window caps its groups.
        // The writer must stay free to acknowledge a completion even when several
        // retained groups are waiting in publication order.
        let (submit, seals) = crossbeam_channel::unbounded::<(usize, Group<RevisionInfo>)>();
        let (verified, checks) = crossbeam_channel::unbounded();
        let (send, events) = crossbeam_channel::unbounded();
        let context = &ctx;
        let verifier = std::thread::Builder::new().name("capture-verify".into()).spawn_scoped(
            scope,
            move || {
                for (id, group) in seals {
                    if verified.send((id, context.verify(group))).is_err() {
                        break;
                    }
                }
            },
        )?;
        let publisher_thread = std::thread::Builder::new()
            .name("capture-complete".into())
            .spawn_scoped(scope, move || installer::run(context, checks, send))?;
        let mut writer = Writer {
            ctx: &ctx,
            submit,
            receipts: Default::default(),
            groups: Default::default(),
            flight: Default::default(),
            stages: Default::default(),
            error: None,
        };
        let result = writer.drive(options, publisher, &requests, &reply, events);
        drop(writer.submit);
        verifier.join().map_err(|_| Error::Integrity("capture verifier panicked".into()))?;
        let published = publisher_thread
            .join()
            .map_err(|_| Error::Integrity("completion coordinator panicked".into()))?;
        let cleanup = ctx.dest.archive.discard_lane_stages(writer.stages.into_values().collect());
        result.and(published).and(cleanup)
    })
}

struct Writer<'a, 'b> {
    ctx: &'a Context<'b>,
    submit: Sender<(usize, Group<RevisionInfo>)>,
    receipts: Receipts,
    groups: VecDeque<Group>,
    flight: HashMap<usize, Flight>,
    stages: HashMap<i64, LaneStage>,
    error: Option<Error>,
}

impl Writer<'_, '_> {
    fn credits(&self) -> usize {
        self.flight.values().filter(|f| f.private_credit).count()
    }

    fn can_submit(&self, completing: Option<usize>) -> bool {
        // A folded seal can use the credit of the completion in its transaction.
        let released = completing.is_some_and(|id| self.flight[&id].private_credit);
        self.groups.front().is_some_and(|g| {
            self.credits() - usize::from(released) < PRIVATE_GROUPS || !g.needs_seal()
        })
    }

    fn overlaps(&self, w: &Window) -> bool {
        let busy = |id: &str| self.flight.values().any(|f| f.sources.contains(id));
        w.queue.iter().zip(&self.ctx.files[w.first..]).any(|(item, file)| {
            if file.id.as_deref().is_some_and(busy) {
                return true;
            }
            let scan = match item {
                Some(Prepared::Native(f)) => f.parsed.as_deref(),
                Some(Prepared::Retained { parsed, .. }) => parsed.as_deref(),
                _ => None,
            };
            scan.into_iter()
                .flat_map(|s| s.references.iter().flatten())
                .filter_map(|r| r.local.as_ref())
                .any(|t| busy(&t.source))
        })
    }

    fn drive(
        &mut self,
        options: &BackupOptions,
        publisher: &Publisher<'_>,
        requests: &Receiver<Window>,
        reply: &Sender<Window>,
        events: Receiver<Event>,
    ) -> Result<()> {
        let mut window = None;
        let mut closed = false;
        let mut delivery = None;
        loop {
            if self.error.is_none() && self.ctx.stop.check().is_err() {
                self.error = Some(Error::Cancelled);
            }
            if let Some(event) = delivery.take().or_else(|| events.try_recv().ok()) {
                match event {
                    Event::Complete(id, inputs, ack) => {
                        self.ctx.members.complete(inputs);
                        self.write(Some((id, ack)));
                    }
                    Event::Rejected(id, error) => {
                        self.flight.remove(&id).expect("rejected group");
                        if let Some(e) = error {
                            self.error.get_or_insert(e);
                        }
                    }
                    Event::Finished(id, result) => {
                        self.flight.remove(&id).expect("published group");
                        match result {
                            Ok(installed) => self.receipts.installed.extend(installed.outputs),
                            Err(e) => {
                                self.error.get_or_insert(e);
                            }
                        }
                    }
                }
                continue;
            }
            if self.error.is_none() && self.groups.is_empty() {
                if window.is_none() {
                    match requests.try_recv() {
                        Ok(w) => window = Some(w),
                        Err(crossbeam_channel::TryRecvError::Disconnected) => closed = true,
                        _ => {}
                    }
                }
                if window.as_ref().is_some_and(|w| !self.overlaps(w)) {
                    let mut w = window.take().unwrap();
                    let end = w.first + w.queue.len();
                    match commit::admit(
                        self.ctx.dest,
                        options,
                        publisher,
                        &self.ctx.files[w.first..end],
                        &mut w,
                        end == self.ctx.files.len(),
                    ) {
                        Ok(groups) => {
                            let mut cache =
                                self.ctx.dest.archive.run_files.lock().expect("run files");
                            cache.windows += 1;
                            cache.groups += groups.len() as u64;
                            self.receipts
                                .windows
                                .push_back((w, groups.iter().map(Group::len).sum()));
                            self.groups.extend(groups);
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
            }
            if self.error.is_none() && self.can_submit(None) {
                self.write(None);
                continue;
            }
            // No seal is ready to carry the pending memberships.
            if !self.ctx.members.is_empty() {
                self.write(None);
            }
            if self.error.is_none() {
                self.receipts.deliver(reply);
            }
            if self.flight.is_empty() {
                if let Some(e) = self.error.take() {
                    return Err(e);
                }
                if window.is_some() {
                    continue;
                }
                if closed {
                    return Ok(());
                }
                match requests.recv() {
                    Ok(w) => window = Some(w),
                    Err(_) => closed = true,
                }
            } else if closed || self.error.is_some() || window.is_some() || !self.groups.is_empty()
            {
                delivery = Some(
                    events
                        .recv()
                        .map_err(|_| Error::Integrity("publication worker disconnected".into()))?,
                );
            } else {
                crossbeam_channel::select! {
                    recv(requests)->r=>match r{Ok(w)=>window=Some(w),Err(_)=>closed=true},
                    recv(events)->e=>delivery=Some(e.map_err(|_| Error::Integrity("publication worker disconnected".into()))?),
                }
            }
        }
    }

    fn write(&mut self, ack: Option<(usize, Sender<EvidenceBatch>)>) {
        let group = if self.error.is_none()
            && self.ctx.stop.check().is_ok()
            && self.can_submit(ack.as_ref().map(|(id, _)| *id))
        {
            self.groups.pop_front()
        } else {
            None
        };
        let (files, inputs) = group.map(Group::split).unwrap_or_default();
        let mut output = WriteBatch::default();
        let needs_seal = inputs.iter().any(|(_, f)| f.sources().any(|s| s.bytes.is_some()));
        let private = if needs_seal {
            inputs
        } else {
            output.sealed = inputs
                .into_iter()
                .map(|(i, f)| {
                    (
                        i,
                        f.map_payload(&mut |_, _| -> Result<RevisionInfo> {
                            unreachable!("retained input")
                        })
                        .unwrap(),
                    )
                })
                .collect();
            vec![]
        };
        let archive = self.ctx.dest.archive;
        let run = self.ctx.dest.run;
        let result = archive.write_capture_batch(
            run,
            private,
            &self.ctx.members,
            self.ctx.stop,
            &mut output,
        );
        if let Err(e) = result {
            self.error.get_or_insert(e);
            // A private seal may have rolled back a folded completion. Drain the
            // already fenced receipts on their own and return their committed IDs.
            if ack.is_some()
                && archive
                    .write_capture_batch(run, vec![], &self.ctx.members, self.ctx.stop, &mut output)
                    .is_err()
            {
                self.ctx.members.withdraw_completions();
            }
        }
        for stage in output.stages {
            self.stages.insert(stage.revision.unwrap(), stage);
        }
        for info in output.saved.revisions.values() {
            self.stages.remove(&info.id);
        }
        for refs in output.saved.references.values() {
            for (info, _, _) in &refs.targets {
                self.stages.remove(&info.id);
            }
        }
        self.receipts.events.extend(std::mem::take(&mut output.saved.events));
        if let Some((id, ack)) = ack {
            self.flight.get_mut(&id).expect("acknowledged group").private_credit = false;
            let _ = ack.send(output.saved);
        }
        if !output.sealed.is_empty() && self.error.is_none() && self.ctx.stop.check().is_ok() {
            let mut by_ordinal: HashMap<_, _> = output.sealed.into_iter().collect();
            let group = Group(
                files
                    .into_iter()
                    .filter_map(|file| by_ordinal.remove(&file.ordinal).map(|f| (file, f)))
                    .collect(),
            );
            #[cfg(test)]
            if let Some(hook) = &self.ctx.options.after_private_seal {
                let infos: Vec<_> = group.sources().filter_map(|f| f.bytes.clone()).collect();
                if !infos.is_empty()
                    && let Err(e) = hook(archive, &infos)
                {
                    self.error = Some(e);
                    return;
                }
            }
            let sources = group.sources().map(|f| f.source.id.clone()).collect();
            let id = group.0[0].0.ordinal;
            if self.submit.send((id, group)).is_ok() {
                self.flight.insert(id, Flight { sources, private_credit: needs_seal });
            } else {
                self.error = Some(Error::Integrity("capture verifier disconnected".into()));
            }
        }
    }
}
