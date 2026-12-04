import { mount } from 'svelte';
import '../design/base.css';
import App from './App.svelte';

mount(App, { target: document.getElementById('app')! });
