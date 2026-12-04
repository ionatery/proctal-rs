import { mount } from 'svelte';
import '../design/base.css';
import Overlay from './Overlay.svelte';

mount(Overlay, { target: document.getElementById('app')! });
