import argparse
import json
import sqlite3
import subprocess
import uuid
from contextlib import closing
from pathlib import Path


def store_path():
    directory = subprocess.check_output(['git', 'rev-parse', '--absolute-git-dir'], text=True).strip()
    return Path(directory, 'feedback-v1.sqlite')


class Run:
    def __init__(self, scenario, revision):
        self.id = str(uuid.uuid4())
        self.path = store_path()
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute('pragma journal_mode=wal')
            db.execute('create table if not exists runs(run_id text primary key, scenario text, revision text, verdict text, elapsed_ms integer, started_at text default current_timestamp)')
            db.execute('create table if not exists events(seq integer primary key, run_id text, kind text, elapsed_ms integer)')
            db.execute('create index if not exists events_run on events(run_id, seq)')
            db.execute('create table if not exists reports(run_id text primary key, payload text not null)')
            db.execute('insert into runs(run_id, scenario, revision, verdict) values(?,?,?,?)', (self.id, scenario, revision, 'unknown'))

    def event(self, kind, elapsed_ms):
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute('insert into events(run_id,kind,elapsed_ms) values(?,?,?)', (self.id, kind, elapsed_ms))

    def finish(self, verdict, elapsed_ms, report=None):
        with closing(sqlite3.connect(self.path)) as db, db:
            if report is not None:
                db.execute('insert into reports values(?,?)', (self.id, json.dumps(report)))
            db.execute('update runs set verdict=?, elapsed_ms=? where run_id=?', (verdict, elapsed_ms, self.id))
            db.execute('insert into events(run_id,kind,elapsed_ms) values(?,?,?)', (self.id, verdict, elapsed_ms))


def query(tool, arguments):
    path = store_path()
    if not path.exists():
        if tool in ('run_list', 'run_metrics'):
            return {'runs' if tool == 'run_list' else 'groups': []}
        raise ValueError('Run not found in this worktree')
    with closing(sqlite3.connect(path.as_uri() + '?mode=ro', uri=True)) as db:
        db.row_factory = sqlite3.Row
        if tool == 'run_metrics':
            return {'groups': [dict(r) for r in db.execute('select verdict, count(*) as runs, avg(elapsed_ms) as mean_elapsed_ms from runs group by verdict')]}
        if tool == 'run_list':
            return {'runs': [dict(r) for r in db.execute('select * from runs order by rowid desc limit 32')]}
        run = db.execute('select * from runs where run_id=?', (arguments['run_id'],)).fetchone()
        if run is None:
            raise ValueError('Run not found in this worktree')
        if tool == 'run_summary':
            summary = dict(run)
            if db.execute("select 1 from sqlite_master where type='table' and name='reports'").fetchone():
                report = db.execute('select payload from reports where run_id=?', (run['run_id'],)).fetchone()
                if report:
                    summary.update(json.loads(report[0]))
            return summary
        after = arguments.get('after', 0)
        limit = arguments.get('limit', 32)
        if tool != 'run_events' or not 1 <= limit <= 256 or after < 0:
            raise ValueError('Invalid event query')
        events = [dict(r) for r in db.execute('select seq,kind,elapsed_ms from events where run_id=? and seq>? order by seq limit ?', (run['run_id'], after, limit))]
        return {'events': events, 'next_cursor': events[-1]['seq'] if events else after}


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    actions = parser.add_subparsers(dest='tool', required=True)
    actions.add_parser('export_runs', help='Stream a consistent snapshot of runs as NDJSON for offline analysis')
    for name in ('run_list', 'run_metrics', 'run_summary', 'run_events'):
        action = actions.add_parser(name)
        if name in ('run_summary', 'run_events'):
            action.add_argument('run_id')
        if name == 'run_events':
            action.add_argument('--after', type=int, default=0)
    args = vars(parser.parse_args())
    tool = args.pop('tool')
    if tool == 'export_runs':
        path = store_path()
        if path.exists():
            with closing(sqlite3.connect(path.as_uri() + '?mode=ro', uri=True)) as db:
                db.row_factory = sqlite3.Row
                for row in db.execute('select * from runs order by rowid'):
                    print(json.dumps(dict(row)))
    else:
        print(json.dumps(query(tool, args)))
