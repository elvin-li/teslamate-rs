import { render } from 'preact';
import 'leaflet/dist/leaflet.css';
import './styles/app.scss';
import { App } from './App';

render(<App />, document.getElementById('app')!);
