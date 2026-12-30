"""Genera animaciones desde cuatro dibujos articulados por estado."""
import json
import os
from pathlib import Path
from PIL import Image, ImageChops
from rembg import remove, new_session

ROOT = Path(__file__).resolve().parent
STATES = ('reposo', 'saludo', 'pensando', 'explicando', 'procesando', 'exito', 'aviso', 'error')
SIZE, COUNT, DURATION = 512, 24, 50
os.environ.setdefault('U2NET_HOME', str(ROOT))

def keyframes(state, session):
    folder = ROOT / 'keyframes' / state
    existing = [folder / f'{i:03}.png' for i in range(4)]
    if all(p.exists() for p in existing):
        return [Image.open(p).convert('RGBA') for p in existing]
    sheet = Image.open(ROOT / 'keyframes-originales' / f'{state}.png').convert('RGB')
    w, h = sheet.size
    cells = [sheet.crop(box) for box in ((0,0,w//2,h//2),(w//2,0,w,h//2),(0,h//2,w//2,h),(w//2,h//2,w,h))]
    cutouts = [remove(cell, session=session).convert('RGBA') for cell in cells]
    boxes = [im.getchannel('A').point(lambda a: 255 if a > 32 else 0).getbbox() for im in cutouts]
    if any(box is None for box in boxes): raise ValueError(f'Celda vacía: {state}')
    scale = min(470/max(b[2]-b[0] for b in boxes), 464/max(b[3]-b[1] for b in boxes))
    folder.mkdir(parents=True, exist_ok=True)
    output = []
    for i, (im, box) in enumerate(zip(cutouts, boxes)):
        crop = im.crop(box)
        crop = crop.resize((round(crop.width*scale), round(crop.height*scale)), Image.Resampling.LANCZOS)
        canvas = Image.new('RGBA', (SIZE, SIZE))
        canvas.alpha_composite(crop, ((SIZE-crop.width)//2, 484-crop.height))
        canvas.save(folder / f'{i:03}.png')
        output.append(canvas)
    return output

def main():
    session = None
    manifest_path = ROOT / 'manifest.json'
    manifest = json.loads(manifest_path.read_text(encoding='utf-8'))
    manifest['version'] = '2.0.0'
    manifest['animation'] = '4 dibujos articulados por estado; 24 fotogramas interpolados a 20 fps; APNG y WebP'
    selected = os.environ.get('SLICY_STATES')
    for state in (tuple(selected.split(',')) if selected else STATES):
        print(f'Procesando {state}...', flush=True)
        if not all((ROOT / 'keyframes' / state / f'{i:03}.png').exists() for i in range(4)):
            session = session or new_session('u2netp')
        keys = keyframes(state, session)
        if any(ImageChops.difference(keys[i], keys[i+1]).getbbox() is None for i in range(3)):
            raise ValueError(f'Keyframes duplicados: {state}')
        folder = ROOT / 'frames' / state
        folder.mkdir(parents=True, exist_ok=True)
        frames = []
        for i in range(COUNT):
            phase = i / COUNT * 4 if state not in ('saludo','exito','error') else i / (COUNT-1) * 3
            left = int(phase)
            right = (left+1)%4 if state not in ('saludo','exito','error') else min(left+1, 3)
            frame = Image.blend(keys[left], keys[right], phase-left)
            frame.save(folder / f'{i:03}.png')
            frames.append(frame)
        anim = ROOT / 'animations'
        anim.mkdir(exist_ok=True)
        frames[0].save(anim / f'{state}.png', save_all=True, append_images=frames[1:], duration=DURATION, loop=0, disposal=2, blend=0)
        frames[0].save(anim / f'{state}.webp', save_all=True, append_images=frames[1:], duration=DURATION, loop=0, lossless=True, quality=100, method=1)
        atlas = Image.new('RGBA', (SIZE*COUNT, SIZE))
        for i, frame in enumerate(frames): atlas.alpha_composite(frame, (i*SIZE, 0))
        sheets = ROOT / 'sheets'
        sheets.mkdir(exist_ok=True)
        atlas.save(sheets / f'{state}.png')
        manifest['states'][state].update(keyframes=f'keyframes/{state}/', keyframeCount=4, frameCount=COUNT)
    manifest_path.write_text(json.dumps(manifest, ensure_ascii=False, indent=2)+'\n', encoding='utf-8')

if __name__ == '__main__': main()
