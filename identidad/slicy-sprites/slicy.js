/** Sprites de Slicy para el asistente de 3D Slicer. Sin dependencias. */
export const SLICY_STATES = Object.freeze(['reposo','saludo','pensando','explicando','procesando','exito','aviso','error']);
export function setSlicyState(element,state){
  if(!element || !SLICY_STATES.includes(state)) throw new Error(`Estado de Slicy inválido: ${state}`);
  const image=element.querySelector('.slicy__sprite');
  if(!image) throw new Error('Falta .slicy__sprite');
  element.dataset.state=state;
  const reduced=window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
  image.src=new URL(reduced?`./poses/${state}.png`:`./animations/${state}.webp`,import.meta.url).href;
  element.dataset.render='frames';
  image.alt=`Slicy: ${state}`;
  return state;
}
export function createSlicy({state='reposo',size=260}={}){
  const element=document.createElement('div');element.className='slicy';element.style.setProperty('--slicy-size',`${size}px`);
  const image=document.createElement('img');image.className='slicy__sprite';image.decoding='async';element.append(image);
  setSlicyState(element,state);return element;
}
