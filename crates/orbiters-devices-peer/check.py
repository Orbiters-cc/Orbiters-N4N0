"""Loopback smoke test. Pass the server worktree and a built n4n0-devices-peer."""
from pathlib import Path
import contextlib, json, os, sqlite3, subprocess, sys, tempfile, time

backend = Path(sys.argv[1]).resolve() / 'backend'
binary = Path(sys.argv[2]).resolve()
temp = tempfile.TemporaryDirectory(prefix='n4n0-sync-')
root = Path(temp.name)
env = dict(os.environ, HOME=str(root), ORBITERS_SETUP_SANDBOX=str(root/'sandbox'),
           NODE_ENV='test', ORBITERS_NO_NETWORK_LISTENING='1')
children = {}

def wait_for(label, check, timeout=90):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        for name, child in children.items():
            if child.poll() is not None:
                raise RuntimeError(f'{name} exited with {child.returncode}')
        result = check()
        if result:
            print(label, flush=True)
            return result
        time.sleep(1.5)
    raise RuntimeError(label + ' timed out')

def start(name):
    folder = root/name
    (folder/'media').mkdir(parents=True,exist_ok=True)
    children[name] = subprocess.Popen([binary,'run','--dir',folder,'--store','file',
        '--name',name,'--env','development','--member','713','--server',url,
        '--token-file',root/'token','--link','--bind',('loopback4' if os.getenv('N4N0_TEST_IPV4_ONLY') else 'loopback'),'--lan','off',
        '--pictures',folder/'media','--app-thumbs','--history','usr_fixture'],env=env,stdout=subprocess.DEVNULL)

def ctl(name,*args):
    return json.loads(subprocess.check_output([binary,'ctl','--dir',root/name,*args],env=env,timeout=45))

def stop(name):
    child=children.pop(name)
    try:
        if name!='server':
            ctl(name,'quit')
            child.wait(timeout=10)
    finally:
        if child.poll() is None:
            child.terminate()
            child.wait(timeout=10)

def query(name,sql):
    with contextlib.closing(sqlite3.connect(root/name/'history.sqlite3')) as db, db:
        return db.execute(sql).fetchall()

try:
    children['server']=subprocess.Popen(['node','test/fixtures/n4n0DevicesLocal.js',root],
        cwd=backend,env=env,stdout=subprocess.DEVNULL)
    wait_for('loopback server ready',lambda:(root/'port').exists())
    url='http://127.0.0.1:'+(root/'port').read_text()
    media=root/'Desk'/'media'
    (media/'capture').mkdir(parents=True)
    desktop=Path(__file__).resolve().parents[1]/'orbiters-desktop'
    (media/'photo.png').write_bytes((desktop/'assets/128x128@2x.png').read_bytes())
    (media/'movie.mp4').write_bytes((desktop/'src/controller/testdata/dusk-320x180-2s.mp4').read_bytes())
    capture=media/'capture'
    (capture/'manifest.json').write_text(json.dumps({'format':'orbiters.session','version':1,
        'stats':{'frames':1,'keyframes':1,'depth_frames':1}}))
    (capture/'frames.bin').write_bytes(bytes(256))
    (capture/'keyframes').mkdir()
    (capture/'depth').mkdir()
    image=b'qoif'+bytes.fromhex('00000002000000020300fe96c3e1c20000000000000001')
    (capture/'keyframes/000000.qoi').write_bytes(image)
    (capture/'depth/000000.d16').write_bytes(bytes(8))
    (capture/'thumbnail.qoi').write_bytes(image)
    (capture/'thumbnail-picture-v2.qoi').write_bytes(image)
    start('Desk')
    start('Laptop')
    wait_for('both control folders ready',lambda:all((root/n/'ctl').is_dir() for n in ('Desk','Laptop')))
    wait_for('automatic membership and direct link',lambda: any('direct' in (d['path'] or '') for d in ctl('Laptop','devices')['devices']))
    # The peer timestamps its events. Polling the control socket would round
    # a fast connection up to the interval between two checks.
    def connected(name):
        lines = (root/name/'events.jsonl').read_text().splitlines(keepends=True)
        return any('link-status' in line and 'direct (' in line and line.endswith('\n') for line in lines)
    wait_for('direct status on both peers',lambda:all(connected(n) for n in ('Desk','Laptop')))
    for name in ('Desk','Laptop'):
        events = [json.loads(line) for line in (root/name/'events.jsonl').read_text().splitlines(keepends=True) if line.endswith('\n')]
        joined = next(e['at'] for e in events if e['event']=='link' and e.get('running'))
        direct = next(e['at'] for e in events if e['event']=='link-status' and any(v.startswith('direct') for v in e['peers'].values()))
        print(name, 'link start to first direct status (ms)', direct-joined, flush=True)
    wait_for('all three media kinds indexed',lambda:ctl('Laptop','pictures')['others']==3)
    tiles=ctl('Laptop','pictures')['tiles']
    for tile in tiles:
        assert ctl('Laptop','thumb',tile['id']).get('verified'), tile['name']
        kept=ctl('Laptop','keep',tile['id'])
        assert kept.get('verified'),kept
        src=media/tile['name']
        dst=Path(kept['kept'])
        for part in src.rglob('*') if src.is_dir() else [src]:
            if part.is_file() and not part.name.startswith('.'):
                assert part.read_bytes()==(dst/part.relative_to(src) if src.is_dir() else dst).read_bytes(), part
        print('verified thumbnail and bytes',tile['name'],flush=True)
    for name in ['Desk','Laptop']:
        wait_for('history ready '+name,lambda:query(name,"SELECT name FROM sqlite_master WHERE name='device_changes'"))
        query(name,"INSERT INTO stays VALUES(10,'world',0,30,'Room','45')")
    query('Desk',"INSERT INTO watched VALUES(101,'https://example.test/1',0,'Test','Room')")
    query('Laptop',"INSERT INTO users(vrc_id,name) VALUES('usr_one','Player')")
    query('Laptop',"INSERT INTO sessions VALUES((SELECT id FROM users WHERE vrc_id='usr_one'),0,100,200)")
    wait_for('records merged both ways',lambda:query('Laptop','SELECT title FROM watched')==[('Test',)] and query('Desk','SELECT name FROM users JOIN sessions ON users.id=sessions.user_idx')==[('Player',)])
    assert all(query(n,'SELECT count(*) FROM stays')==[(1,)] for n in ('Desk','Laptop'))
    # Save Desk's current database. Advance the other computer's cursor more
    # than five rows, then roll Desk back with both its side files left in place.
    with contextlib.closing(sqlite3.connect(root/'Desk'/'history.sqlite3')) as db, contextlib.closing(sqlite3.connect(root/'older')) as older:
        db.backup(older)
    generation=query('Desk','SELECT generation FROM device_stream')
    query('Desk',"WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<500) INSERT INTO sessions SELECT (SELECT id FROM users WHERE vrc_id='usr_one'),1,i,i+4 FROM n")
    wait_for('500 recorder sessions received',lambda:query('Laptop','SELECT count(*) FROM sessions WHERE source=1')==[(500,)])
    stop('Desk')
    wait_for('machine offline',lambda:all('direct' not in (d['path'] or '') for d in ctl('Laptop','devices')['devices']))
    assert ctl('Laptop','pictures')['others']==3
    assert query('Laptop','SELECT title FROM watched')==[('Test',)]
    query('Laptop','DELETE FROM watched')
    with contextlib.closing(sqlite3.connect(root/'Desk'/'history.sqlite3')) as db, contextlib.closing(sqlite3.connect(root/'older')) as older:
        older.backup(db)
    query('Desk',"DROP TRIGGER device_stays_INSERT")
    query('Desk',"WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5) INSERT INTO stays SELECT i+30,'new',0,1,'New','99' FROM n")
    start('Desk')
    wait_for('restored database sent five new visits',lambda:query('Laptop',"SELECT count(*) FROM stays WHERE world='new'")==[(5,)],30)
    assert generation != query('Desk','SELECT generation FROM device_stream')
    wait_for('restored device recovered 500 recorder sessions',lambda:query('Desk','SELECT count(*) FROM sessions WHERE source=1')==[(500,)])
    for name in ['Desk', 'Laptop']:
        backup=root/name/'history.before-device-sync'
        assert backup.exists() and (root/name/'history.device-watermark').exists()
        with contextlib.closing(sqlite3.connect(backup)) as saved:
            assert saved.execute('PRAGMA quick_check').fetchone()==('ok',)
            assert not saved.execute("SELECT name FROM sqlite_master WHERE name='device_changes'").fetchall()
    print('both pre-trigger backups verified',flush=True)
    wait_for('reconnected and applied offline deletion',lambda:not query('Desk','SELECT title FROM watched'))
    other=next(d['id'] for d in ctl('Laptop','devices')['devices'] if not d['me'])
    ctl('Laptop','remove',other)
    wait_for('removed device lost membership',lambda:ctl('Desk','devices')['status']=='Removed')
    time.sleep(5)
    assert ctl('Desk','devices')['status']=='Removed'
    assert len(ctl('Laptop','devices')['devices'])==1
    print('removed device stayed out')
finally:
    for name in reversed(list(children)):
        stop(name)
    temp.cleanup()
